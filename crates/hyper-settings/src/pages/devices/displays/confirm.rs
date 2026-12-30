// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/DisplayConfigTab.qml (the pending changes and their apply and revert)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the text and the length of the countdown of "Keep these display settings?" (docs/SETTINGS.md section 5.5).
//
// Owner: settings-devices.

/// How long the confirmation waits before it reverts the change.
pub const SECONDS: u32 = 15;

/// The countdown's sentence.
pub fn countdown_text(remaining: u32) -> String {
    if remaining == 1 {
        "The display settings go back in 1 second.".to_owned()
    } else {
        format!("The display settings go back in {remaining} seconds.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_countdown_is_fifteen_seconds_and_counts_in_words() {
        assert_eq!(SECONDS, 15);
        assert_eq!(
            countdown_text(15),
            "The display settings go back in 15 seconds."
        );
        assert_eq!(
            countdown_text(1),
            "The display settings go back in 1 second."
        );
    }
}
