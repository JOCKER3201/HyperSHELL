// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/lockGuard.js
// See LICENSES/Apache-2.0.txt.

use serde_json::Value;

// Whether to ask Hyprland for the session lock. Hyprland denies a new lock while the session is already locked, by
// another locker or by a lock whose client died, unless misc:allow_session_lock_restore is on; and the runtime does not
// survive that denial (it uses the denied lock and the compositor ends the connection, taking the whole shell down).
// So the shell asks first: `hyprctl -j locked` and `hyprctl -j getoption misc:allow_session_lock_restore`.

// From `hyprctl -j locked`: true, false, or null when unknown (not Hyprland, no answer).
pub fn session_locked(text: &str) -> Option<bool> {
    serde_json::from_str::<Value>(text)
        .ok()?
        .get("locked")?
        .as_bool()
}

// From `hyprctl -j getoption misc:allow_session_lock_restore`: true, false, or null when unknown.
pub fn restore_allowed(text: &str) -> Option<bool> {
    let option: Value = serde_json::from_str(text).ok()?;
    if let Some(flag) = option.get("bool").and_then(Value::as_bool) {
        return Some(flag);
    }
    option
        .get("int")
        .and_then(Value::as_f64)
        .map(|number| number != 0.0)
}

// Whether a lock request may go out. When nothing is known, it goes: a compositor other than Hyprland is not asked.
pub fn may_request(locked: Option<bool>, restore: Option<bool>) -> bool {
    if locked != Some(true) {
        return true;
    }
    restore != Some(false)
}

#[cfg(test)]
mod tests {
    use super as lock_guard;

    #[test]
    fn lock_guard() {
        assert_eq!(
            lock_guard::session_locked(r#"{ "locked": true }"#),
            Some(true)
        );
        assert_eq!(
            lock_guard::session_locked(r#"{ "locked": false }"#),
            Some(false)
        );
        assert_eq!(lock_guard::session_locked(""), None);
        assert_eq!(
            lock_guard::restore_allowed(
                r#"{"option": "misc:allow_session_lock_restore", "bool": false, "set": true }"#
            ),
            Some(false)
        );
        assert_eq!(
            lock_guard::restore_allowed(
                r#"{"option": "misc:allow_session_lock_restore", "int": 1, "set": true }"#
            ),
            Some(true)
        );
        assert_eq!(lock_guard::restore_allowed("no such option"), None);
        // Not locked, or nothing known: ask. Locked: ask only when Hyprland lets a lock take over.
        assert!(lock_guard::may_request(Some(false), Some(false)));
        assert!(lock_guard::may_request(None, None));
        assert!(!lock_guard::may_request(Some(true), Some(false)));
        assert!(lock_guard::may_request(Some(true), Some(true)));
        assert!(lock_guard::may_request(Some(true), None));
    }
}
