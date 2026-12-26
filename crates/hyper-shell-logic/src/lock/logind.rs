// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/logind.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: the two regular expressions are matched by hand.

use crate::js::is_space;

// Reading logind's answers as gdbus prints them (LogindLock.qml).

const SESSION_PREFIX: &str = "/org/freedesktop/login1/session/";

// The session's object path from `gdbus call ... Manager.GetSession`, which prints "(objectpath '/org/...',)"; "" when
// there is none. /objectpath\s+'(\/org\/freedesktop\/login1\/session\/[A-Za-z0-9_]+)'/
pub fn session_path(output: &str) -> String {
    let mut from = 0;
    while let Some(found) = output[from..].find("objectpath") {
        let after = from + found + "objectpath".len();
        from = after;
        let rest = &output[after..];
        let spaced = rest.trim_start_matches(is_space);
        if spaced.len() == rest.len() {
            continue;
        }
        let Some(path) = spaced
            .strip_prefix('\'')
            .and_then(|quoted| quoted.strip_prefix(SESSION_PREFIX))
        else {
            continue;
        };
        let name_length = path
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(path.len());
        if name_length > 0 && path[name_length..].starts_with('\'') {
            return format!("{SESSION_PREFIX}{}", &path[..name_length]);
        }
    }
    String::new()
}

/// What a session signal is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionSignal {
    Lock,
    Unlock,
    /// Not the Lock or Unlock signal of this session.
    None,
}

impl SessionSignal {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lock => "lock",
            Self::Unlock => "unlock",
            Self::None => "",
        }
    }
}

// A line of `gdbus monitor` ("<path>: <interface>.<member> (<arguments>)"): "lock" or "unlock" when it is the Lock or
// Unlock signal of this session, else "".
// /^(\S+):\s+org\.freedesktop\.login1\.Session\.(Lock|Unlock)\s/ on the line and a space.
pub fn session_signal(line: &str, path: &str) -> SessionSignal {
    let text = format!("{line} ");
    let Some(token_end) = text.find(is_space) else {
        return SessionSignal::None;
    };
    let token = &text[..token_end];
    let Some(sender) = token.strip_suffix(':').filter(|sender| !sender.is_empty()) else {
        return SessionSignal::None;
    };
    let rest = text[token_end..].trim_start_matches(is_space);
    let Some(member) = rest.strip_prefix("org.freedesktop.login1.Session.") else {
        return SessionSignal::None;
    };
    let signal = if let Some(after) = member.strip_prefix("Lock") {
        (SessionSignal::Lock, after)
    } else if let Some(after) = member.strip_prefix("Unlock") {
        (SessionSignal::Unlock, after)
    } else {
        return SessionSignal::None;
    };
    if !signal.1.starts_with(is_space) || path.is_empty() || sender != path {
        return SessionSignal::None;
    }
    signal.0
}

#[cfg(test)]
mod tests {
    use super as logind;
    use super::SessionSignal::{Lock, None, Unlock};

    #[test]
    fn logind() {
        let path = "/org/freedesktop/login1/session/_34";
        assert_eq!(
            logind::session_path("(objectpath '/org/freedesktop/login1/session/_34',)\n"),
            path
        );
        assert_eq!(
            logind::session_path("Error: GDBus.Error:org.freedesktop.login1.NoSuchSession"),
            ""
        );
        assert_eq!(
            logind::session_signal(
                &format!("{path}: org.freedesktop.login1.Session.Lock ()"),
                path
            ),
            Lock
        );
        assert_eq!(
            logind::session_signal(
                &format!("{path}: org.freedesktop.login1.Session.Unlock ()"),
                path
            ),
            Unlock
        );
        // Another session's signals, and other members, are not ours.
        assert_eq!(
            logind::session_signal(
                "/org/freedesktop/login1/session/_35: org.freedesktop.login1.Session.Lock ()",
                path
            ),
            None
        );
        assert_eq!(
            logind::session_signal(
                &format!("{path}: org.freedesktop.login1.Session.LockedHint ()"),
                path
            ),
            None
        );
        assert_eq!(
            logind::session_signal(
                &format!(
                    "{path}: org.freedesktop.DBus.Properties.PropertiesChanged ('org.freedesktop.login1.Session', {{}}, [])"
                ),
                path
            ),
            None
        );
        assert_eq!(logind::session_signal("", path), None);
        assert_eq!(
            logind::session_signal(
                &format!("{path}: org.freedesktop.login1.Session.Lock ()"),
                ""
            ),
            None
        );
    }
}
