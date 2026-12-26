// Ported from hyper-shell (Apache-2.0):
//   Core/js/uninstall.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: the regular expressions are written out as matchers; `classify` returns the `Classified` enum; the kinds and
// messages the JS gives as strings are enums with `as_str`; `env` is `crate::js::Env`.

use crate::js::Env;

// Which apps the drop target bar offers to uninstall, and how (Launcher3's SecondaryDropTarget offers Uninstall for an
// app the system can remove, AOSP android17-qpr2-release, src/com/android/launcher3/SecondaryDropTarget.java). On a
// desktop the shell can only remove what the user installed outside the package manager: a Flatpak app, through
// flatpak for its own installation (the system one asks polkit), and an AppImage, by deleting the file its entry runs
// and the entry in the user's applications directory, only files the user owns and never through a symbolic link.

// A reverse-DNS application id (Flatpak's rule: at least two dot-separated elements of [A-Za-z0-9_-], not starting
// with a digit): /^[A-Za-z_][\w-]*(\.[A-Za-z_][\w-]*)+$/
pub fn is_app_id(text: &str) -> bool {
    let mut elements = 0;
    for element in text.split('.') {
        let mut chars = element.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        if !(first.is_ascii_alphabetic() || first == '_')
            || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return false;
        }
        elements += 1;
    }
    elements >= 2
}

// The words of a desktop entry's Exec line (Desktop Entry Specification, "The Exec key"): split at spaces outside
// double quotes, with \" \` \$ \\ escaped inside them.
pub fn split_exec(exec_string: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut quoted = false;
    let text: Vec<char> = exec_string.chars().collect();
    let mut i = 0;
    while i < text.len() {
        let ch = text[i];
        if quoted {
            if ch == '\\' && i + 1 < text.len() && matches!(text[i + 1], '"' | '`' | '$' | '\\') {
                i += 1;
                word.push(text[i]);
            } else if ch == '"' {
                quoted = false;
            } else {
                word.push(ch);
            }
        } else if ch == '"' {
            quoted = true;
            in_word = true;
        } else if ch == ' ' || ch == '\t' {
            if in_word {
                words.push(std::mem::take(&mut word));
            }
            word.clear();
            in_word = false;
        } else {
            word.push(ch);
            in_word = true;
        }
        i += 1;
    }
    if in_word {
        words.push(word);
    }
    words
}

fn basename(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// /^[A-Za-z_][A-Za-z0-9_]*=/
fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

// The program an Exec line runs and the words after it, past an `env VAR=value ...` prefix.
fn program(words: &[String]) -> (&str, &[String]) {
    let mut i = 0;
    if words.first().is_some_and(|first| basename(first) == "env") {
        i = 1;
        while i < words.len() && (is_assignment(&words[i]) || words[i].starts_with('-')) {
            i += 1;
        }
    }
    (
        words.get(i).map_or("", String::as_str),
        words.get(i + 1..).unwrap_or(&[]),
    )
}

/// A desktop entry as `classify` reads it: `command` is the Exec line already split, preferred when given.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    pub id: String,
    pub exec_string: String,
    pub command: Vec<String>,
}

/// What an app is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Classified {
    /// The program is flatpak (in any directory) and its first argument `run`; the app id is the first later word that
    /// is an application id and not an option, a file forwarding marker (@@, @@u) or a field code (%u, %F, ...).
    Flatpak { app_id: String },
    /// The program is an absolute path ending in .AppImage (any case).
    AppImage { path: String },
}

impl Classified {
    pub fn kind(&self) -> UninstallKind {
        match self {
            Self::Flatpak { .. } => UninstallKind::Flatpak,
            Self::AppImage { .. } => UninstallKind::AppImage,
        }
    }
}

/// The two kinds of app that can be uninstalled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UninstallKind {
    Flatpak,
    AppImage,
}

// What an app is, from its desktop entry { id, execString, command } (command: the Exec line already split, preferred
// when given):
//   { kind: "flatpak", appId }   the program is flatpak (in any directory) and its first argument `run`; appId is the
//                                first later word that is an application id and not an option, a file forwarding
//                                marker (@@, @@u) or a field code (%u, %F, ...)
//   { kind: "appimage", path }   the program is an absolute path ending in .AppImage (any case)
//   null                         anything else
pub fn classify(entry: Option<&Entry>) -> Option<Classified> {
    let entry = entry?;
    let split;
    let words: &[String] = if entry.command.is_empty() {
        split = split_exec(&entry.exec_string);
        &split
    } else {
        &entry.command
    };
    let (found, args) = program(words);
    if basename(found) == "flatpak" && args.first().is_some_and(|first| first == "run") {
        for word in &args[1..] {
            if word.starts_with('-') || word.starts_with("@@") || word.starts_with('%') {
                continue;
            }
            if is_app_id(word) {
                return Some(Classified::Flatpak {
                    app_id: word.clone(),
                });
            }
        }
        return None;
    }
    if found.starts_with('/') && found.to_lowercase().ends_with(".appimage") {
        return Some(Classified::AppImage {
            path: found.to_string(),
        });
    }
    None
}

// The command that lists the installed apps with their installation.
pub fn flatpak_list_command(flatpak: &str) -> Vec<String> {
    [
        flatpak,
        "list",
        "--app",
        "--columns=application,installation",
    ]
    .iter()
    .map(ToString::to_string)
    .collect()
}

// The installation of an app in that list's output (tab-separated lines): "user", "system", another system
// installation's name, or "" when the app is not listed. An app installed both ways is taken as the user's, whose
// exported entry comes first in XDG_DATA_DIRS.
pub fn flatpak_installation(list_output: &str, app_id: &str) -> String {
    let mut found: Vec<String> = Vec::new();
    for line in list_output.split('\n') {
        let columns: Vec<&str> = line.split('\t').map(crate::js::trim).collect();
        if columns.first() == Some(&app_id)
            && columns
                .get(1)
                .is_some_and(|installation| !installation.is_empty())
        {
            found.push(columns[1].to_string());
        }
    }
    if found.iter().any(|installation| installation == "user") {
        return "user".to_string();
    }
    found.into_iter().next().unwrap_or_default()
}

// The command that removes an app from its installation, without questions (the system installation asks polkit for
// authorization itself).
pub fn flatpak_uninstall_command(flatpak: &str, installation: &str, app_id: &str) -> Vec<String> {
    let place = if installation == "system" {
        "--system".to_string()
    } else if !installation.is_empty() && installation != "user" {
        format!("--installation={installation}")
    } else {
        "--user".to_string()
    };
    [
        flatpak,
        "uninstall",
        "-y",
        "--noninteractive",
        &place,
        app_id,
    ]
    .iter()
    .map(ToString::to_string)
    .collect()
}

// A POSIX sh script removing an AppImage and its entry, run as: sh -c SCRIPT sh APPIMAGE DESKTOP_DIR ENTRY_ID
//   APPIMAGE     the absolute path the entry's Exec runs
//   DESKTOP_DIR  the user's applications directory (appImageDesktopDir)
//   ENTRY_ID     the desktop entry id, without .desktop
// The entry is DESKTOP_DIR/ENTRY_ID.desktop, or (an id made of subdirectories joined by "-") a file named after the
// id's last segment under DESKTOP_DIR whose Exec names the AppImage. Both must be regular files (never a symbolic
// link) owned by the user, else nothing is removed and it exits 1 saying "not owned:" or "missing:" on stderr. It
// prints "removed: PATH" for each file it removed; a failing rm exits 1 too.
pub fn app_image_removal_script() -> String {
    [
        r#"set -u"#,
        r#"appimage=$1 dir=$2 id=$3"#,
        r#"check() {"#,
        r#"    if [ -L "$1" ]; then echo "not owned: $1 is a symbolic link" >&2; return 1; fi"#,
        r#"    if [ ! -f "$1" ]; then echo "missing: $1" >&2; return 1; fi"#,
        r#"    if [ ! -O "$1" ]; then echo "not owned: $1" >&2; return 1; fi"#,
        r#"}"#,
        r#"case $appimage in /*) ;; *) echo "missing: $appimage is not an absolute path" >&2; exit 1 ;; esac"#,
        r#"case $id in */*|''|.*) echo "missing: no desktop entry id" >&2; exit 1 ;; esac"#,
        r#"check "$appimage" || exit 1"#,
        r#"entry=$dir/$id.desktop"#,
        r#"if [ ! -e "$entry" ] && [ ! -L "$entry" ]; then"#,
        r#"    entry=$(find "$dir" -type f -name "${id##*-}.desktop" -exec grep -l -F -- "$appimage" {} + 2> /dev/null | head -n 1)"#,
        r#"    if [ -z "$entry" ]; then echo "missing: no entry for $id in $dir" >&2; exit 1; fi"#,
        r#"fi"#,
        r#"check "$entry" || exit 1"#,
        r#"rm -f -- "$appimage" || exit 1"#,
        r#"echo "removed: $appimage""#,
        r#"rm -f -- "$entry" || exit 1"#,
        r#"echo "removed: $entry""#,
    ]
    .join("\n")
}

// The user's applications directory: $XDG_DATA_HOME/applications, by default ~/.local/share/applications.
// env: { XDG_DATA_HOME, HOME }.
pub fn app_image_desktop_dir(env: &Env) -> String {
    let data_home = match env.get("XDG_DATA_HOME") {
        "" => format!("{}/.local/share", env.get("HOME")),
        data_home => data_home.to_string(),
    };
    format!("{data_home}/applications")
}

/// What to tell the user when uninstalling failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureMessage {
    /// The system installation was refused by polkit.
    NeedsAuthorization,
    /// An AppImage or its entry that is not the user's, or a symbolic link.
    NotOwned,
    Failed,
}

impl FailureMessage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NeedsAuthorization => "needsAuthorization",
            Self::NotOwned => "notOwned",
            Self::Failed => "failed",
        }
    }
}

// What to tell the user when uninstalling failed: "needsAuthorization" (the system installation was refused by polkit),
// "notOwned" (an AppImage or its entry that is not the user's, or a symbolic link), or "failed".
pub fn failure_message(kind: UninstallKind, installation: &str, stderr: &str) -> FailureMessage {
    let text = stderr.to_lowercase();
    let refused = [
        "polkit",
        "authoriz",
        "authentic",
        "not allowed",
        "permission denied",
        "access denied",
    ]
    .iter()
    .any(|needle| text.contains(needle));
    if kind == UninstallKind::Flatpak
        && !installation.is_empty()
        && installation != "user"
        && refused
    {
        return FailureMessage::NeedsAuthorization;
    }
    if kind == UninstallKind::AppImage && text.contains("not owned") {
        return FailureMessage::NotOwned;
    }
    FailureMessage::Failed
}

#[cfg(test)]
mod tests {
    use super as uninstall;
    use super::{Classified, Entry, UninstallKind};
    use crate::js::Env;

    fn entry(exec: &str) -> Entry {
        Entry {
            id: "x".to_string(),
            exec_string: exec.to_string(),
            command: Vec::new(),
        }
    }

    fn classify(exec: &str) -> Option<Classified> {
        uninstall::classify(Some(&entry(exec)))
    }

    fn flatpak(app_id: &str) -> Option<Classified> {
        Some(Classified::Flatpak {
            app_id: app_id.to_string(),
        })
    }

    fn appimage(path: &str) -> Option<Classified> {
        Some(Classified::AppImage {
            path: path.to_string(),
        })
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn flatpak_exec_forms() {
        assert_eq!(
            classify(
                "/usr/bin/flatpak run --branch=stable --arch=x86_64 --command=firefox --file-forwarding org.mozilla.firefox @@u %u @@"
            ),
            flatpak("org.mozilla.firefox")
        );
        assert_eq!(
            classify("flatpak run org.gnome.Calculator"),
            flatpak("org.gnome.Calculator")
        );
        assert_eq!(
            classify(
                "env GDK_BACKEND=x11 /usr/bin/flatpak run --command=app com.example.App_Name %F"
            ),
            flatpak("com.example.App_Name")
        );
        assert_eq!(
            classify("flatpak run --file-forwarding @@ %F @@ org.example.Viewer"),
            flatpak("org.example.Viewer")
        );
        assert_eq!(
            classify("flatpak info org.mozilla.firefox"),
            None,
            "not run"
        );
        assert_eq!(classify("flatpak run --command=sh"), None, "no app id");
        assert_eq!(classify("/usr/bin/firefox %u"), None);
    }

    #[test]
    fn command_list_is_preferred() {
        let parsed = Entry {
            id: "x".to_string(),
            exec_string: "ignored".to_string(),
            command: strings(&["flatpak", "run", "org.kde.kate"]),
        };
        assert_eq!(uninstall::classify(Some(&parsed)), flatpak("org.kde.kate"));
    }

    #[test]
    fn app_images() {
        assert_eq!(
            classify("/opt/apps/Tool-1.2.AppImage %U"),
            appimage("/opt/apps/Tool-1.2.AppImage")
        );
        assert_eq!(
            classify("\"/opt/my apps/tool.appimage\""),
            appimage("/opt/my apps/tool.appimage"),
            "quoted, lower case"
        );
        assert_eq!(
            classify("env APPIMAGELAUNCHER_DISABLE=1 /opt/Tool.APPIMAGE").map(|found| found.kind()),
            Some(UninstallKind::AppImage)
        );
        assert_eq!(
            classify("Tool.AppImage"),
            None,
            "a relative path is refused"
        );
        assert_eq!(classify("/opt/Tool.AppImage.sh"), None);
        assert_eq!(uninstall::classify(None), None);
    }

    #[test]
    fn split_exec() {
        assert_eq!(uninstall::split_exec("a \"b c\" d"), ["a", "b c", "d"]);
        assert_eq!(uninstall::split_exec("\"say \\\"hi\\\"\""), ["say \"hi\""]);
        assert_eq!(uninstall::split_exec("  a   b "), ["a", "b"]);
        assert_eq!(uninstall::split_exec("\"\""), [""]);
    }

    #[test]
    fn installation() {
        let output = "org.mozilla.firefox\tsystem\norg.gnome.Calculator\tuser\norg.both.App\tsystem\norg.both.App\tuser\norg.extra.App\textra\n";
        assert_eq!(
            uninstall::flatpak_installation(output, "org.mozilla.firefox"),
            "system"
        );
        assert_eq!(
            uninstall::flatpak_installation(output, "org.gnome.Calculator"),
            "user"
        );
        assert_eq!(
            uninstall::flatpak_installation(output, "org.both.App"),
            "user",
            "the user's comes first"
        );
        assert_eq!(
            uninstall::flatpak_installation(output, "org.extra.App"),
            "extra"
        );
        assert_eq!(uninstall::flatpak_installation(output, "org.none"), "");
    }

    #[test]
    fn commands() {
        assert_eq!(
            uninstall::flatpak_list_command("flatpak"),
            [
                "flatpak",
                "list",
                "--app",
                "--columns=application,installation"
            ]
        );
        assert_eq!(
            uninstall::flatpak_uninstall_command("flatpak", "user", "org.a.B"),
            [
                "flatpak",
                "uninstall",
                "-y",
                "--noninteractive",
                "--user",
                "org.a.B"
            ]
        );
        assert_eq!(
            uninstall::flatpak_uninstall_command("/mock/flatpak", "system", "org.a.B"),
            [
                "/mock/flatpak",
                "uninstall",
                "-y",
                "--noninteractive",
                "--system",
                "org.a.B"
            ]
        );
        assert_eq!(
            uninstall::flatpak_uninstall_command("flatpak", "extra", "org.a.B")[4],
            "--installation=extra"
        );
    }

    #[test]
    fn desktop_dir() {
        assert_eq!(
            uninstall::app_image_desktop_dir(&Env::new(&[
                ("XDG_DATA_HOME", "/data"),
                ("HOME", "/users/u")
            ])),
            "/data/applications"
        );
        assert_eq!(
            uninstall::app_image_desktop_dir(&Env::new(&[("HOME", "/users/u")])),
            "/users/u/.local/share/applications"
        );
    }

    #[test]
    fn script_takes_its_arguments_in_order() {
        let script = uninstall::app_image_removal_script();
        assert!(script.contains("appimage=$1 dir=$2 id=$3"));
        assert!(script.contains("[ -L "), "symbolic links are refused");
        assert!(script.contains("[ ! -O "), "only the user's files");
        assert!(
            script.find("check \"$entry\" || exit 1") < script.find("rm -f -- \"$appimage\""),
            "both are checked before anything is removed"
        );
    }

    #[test]
    fn failure_messages() {
        use super::FailureMessage::{Failed, NeedsAuthorization, NotOwned};
        let message = uninstall::failure_message;
        assert_eq!(
            message(
                UninstallKind::Flatpak,
                "system",
                "error: Not authorized (polkit)"
            ),
            NeedsAuthorization
        );
        assert_eq!(
            message(
                UninstallKind::Flatpak,
                "system",
                "Flatpak system operation Uninstall not allowed for user"
            ),
            NeedsAuthorization
        );
        assert_eq!(
            message(UninstallKind::Flatpak, "user", "error: not allowed"),
            Failed,
            "only the system installation asks for authorization"
        );
        assert_eq!(
            message(UninstallKind::AppImage, "", "not owned: /opt/x.AppImage"),
            NotOwned
        );
        assert_eq!(
            message(UninstallKind::AppImage, "", "missing: /opt/x.AppImage"),
            Failed
        );
        assert_eq!(message(UninstallKind::Flatpak, "user", ""), Failed);
    }
}
