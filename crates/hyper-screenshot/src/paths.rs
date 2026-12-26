// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/encode.go (GetOutputDir, GenerateFilename)
//   core/internal/utils/paths.go (XDGPicturesDir, ExpandPath)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: `DMS_SCREENSHOT_DIR` is `HYPER_SCREENSHOT_DIR`; the environment is a lookup function so tests inject it; the
// local time comes from `localtime_r`. `ExpandPath` (a leading `~`, then `$VAR` and `${VAR}`) follows Go's
// `os.Expand` rules, written from its documentation.
//
// Owner: app-screenshot.

use std::ffi::OsString;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::time::SystemTime;

use crate::config::Format;

/// The variable that overrides the save directory.
pub const DIR_VARIABLE: &str = "HYPER_SCREENSHOT_DIR";

/// `GetOutputDir` with the process environment.
pub fn output_dir() -> PathBuf {
    output_dir_with(&|name| std::env::var_os(name))
}

/// A variable's value when it is set and not empty.
fn non_empty(env: &dyn Fn(&str) -> Option<OsString>, name: &str) -> Option<OsString> {
    env(name).filter(|value| !value.is_empty())
}

/// `GetOutputDir` with an injected environment: `HYPER_SCREENSHOT_DIR`, else the pictures directory + `Screenshots`
/// (created 0755; the pictures directory when that fails), else `$HOME`, else `.`.
pub fn output_dir_with(env: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    if let Some(dir) = non_empty(env, DIR_VARIABLE) {
        return PathBuf::from(dir);
    }
    if let Some(pictures) = pictures_dir(env) {
        let screenshots = pictures.join("Screenshots");
        let created = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(&screenshots);
        return match created {
            Ok(()) => screenshots,
            Err(_) => pictures,
        };
    }
    if let Some(home) = non_empty(env, "HOME") {
        return PathBuf::from(home);
    }
    PathBuf::from(".")
}

/// `XDGPicturesDir`: `$XDG_PICTURES_DIR`, else the `XDG_PICTURES_DIR=` line of `$XDG_CONFIG_HOME/user-dirs.dirs`
/// (default `$HOME/.config`), quotes trimmed; expanded; `None` when neither. A variable whose expansion fails (a `~`
/// without `$HOME`) falls through to the file, as Go does.
pub fn pictures_dir(env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if let Some(dir) = non_empty(env, "XDG_PICTURES_DIR")
        && let Some(expanded) = expand_path(&dir.to_string_lossy(), env)
    {
        return Some(PathBuf::from(expanded));
    }
    let config_home = match non_empty(env, "XDG_CONFIG_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(non_empty(env, "HOME")?).join(".config"),
    };
    let text = std::fs::read_to_string(config_home.join("user-dirs.dirs")).ok()?;
    const PREFIX: &str = "XDG_PICTURES_DIR=";
    for line in text.split('\n') {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(value) = line.strip_prefix(PREFIX) else {
            continue;
        };
        // PORT: Go's `filepath.Clean("")` is `.`, which made an empty value the working directory; an empty value
        // is no pictures directory here.
        let value = value.trim_matches('"');
        if value.is_empty() {
            return None;
        }
        return expand_path(value, env).map(PathBuf::from);
    }
    None
}

/// `ExpandPath` (dux-go's `paths.ExpandPath`): `$VAR` and `${VAR}` first (`os.ExpandEnv`), then a leading `~` of the
/// result joined to `$HOME` (`filepath.Join(home, rest)`), then `filepath.Clean`. `None` when a `~` needs the home
/// directory and `$HOME` is unset or empty (`os.UserHomeDir`'s error).
pub fn expand_path(path: &str, env: &dyn Fn(&str) -> Option<OsString>) -> Option<String> {
    let expanded = expand_variables(path, &|name| {
        env(name)
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    let expanded = match expanded.strip_prefix('~') {
        Some(rest) => {
            let home = non_empty(env, "HOME")?;
            format!("{}/{rest}", home.to_string_lossy())
        }
        None => expanded,
    };
    Some(clean(&expanded))
}

/// Go's `filepath.Clean`: the shortest lexically equivalent path (repeated slashes collapsed, `.` removed, `..`
/// removed with the name before it, `..` at the root dropped, no trailing slash); `.` for an empty result.
pub fn clean(path: &str) -> String {
    String::from_utf8(clean_bytes(path.as_bytes())).unwrap_or_else(|error| {
        // Cleaning only drops whole components between `/`s: UTF-8 stays UTF-8.
        String::from_utf8_lossy(error.as_bytes()).into_owned()
    })
}

/// [`clean`] on the bytes of a path (paths need not be UTF-8).
fn clean_bytes(path: &[u8]) -> Vec<u8> {
    let rooted = path.first() == Some(&b'/');
    let mut parts: Vec<&[u8]> = Vec::new();
    for part in path.split(|byte| *byte == b'/') {
        match part {
            b"" | b"." => {}
            b".." => match parts.last() {
                Some(&last) if last != b".." => {
                    parts.pop();
                }
                _ if rooted => {}
                _ => parts.push(b".."),
            },
            name => parts.push(name),
        }
    }
    let joined = parts.join(&b'/');
    match (rooted, joined.is_empty()) {
        (true, _) => [b"/".as_slice(), &joined].concat(),
        (false, true) => b".".to_vec(),
        (false, false) => joined,
    }
}

/// Go's `filepath.Join(dir, name)`: the two joined with a `/` and cleaned. Unlike `Path::join`, an absolute or `..`
/// name stays relative to `dir` lexically: `join("/shots", "/etc/x")` is `/shots/etc/x`. (The tests' form of
/// [`join_path`].)
#[cfg(test)]
fn join(dir: &str, name: &str) -> String {
    let joined = join_path(std::path::Path::new(dir), name);
    joined.to_string_lossy().into_owned()
}

/// [`join`] for a directory that need not be UTF-8.
pub fn join_path(dir: &std::path::Path, name: &str) -> PathBuf {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let dir = dir.as_os_str().as_bytes();
    let joined = match (dir.is_empty(), name.is_empty()) {
        (true, true) => Vec::new(),
        (true, false) => clean_bytes(name.as_bytes()),
        (false, true) => clean_bytes(dir),
        (false, false) => clean_bytes(&[dir, b"/", name.as_bytes()].concat()),
    };
    PathBuf::from(OsString::from_vec(joined))
}

/// The `n`th name for a generated file name that is taken (`n` ≥ 2): `screenshot_…_n.png`.
pub fn numbered_filename(name: &str, n: u32) -> String {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("{stem}_{n}.{extension}"),
        _ => format!("{name}_{n}"),
    }
}

/// Go's `os.Expand`: `$name` and `${name}` replaced by `mapping(name)`; invalid syntax is dropped, a `$` without a
/// name stays.
fn expand_variables(text: &str, mapping: &dyn Fn(&str) -> String) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'$' && index + 1 < bytes.len() {
            out.push_str(&text[start..index]);
            let (name, width) = shell_name(&text[index + 1..]);
            match (name, width) {
                (None, 0) => out.push('$'),
                (None, _) => {}
                (Some(name), _) => out.push_str(&mapping(name)),
            }
            index += 1 + width;
            start = index;
        } else {
            index += 1;
        }
    }
    out.push_str(&text[start..]);
    out
}

/// Go's `getShellName`: the name after a `$` and how many bytes it took.
fn shell_name(text: &str) -> (Option<&str>, usize) {
    let bytes = text.as_bytes();
    let special = |byte: u8| b"*#$@!?-".contains(&byte) || byte.is_ascii_digit();
    if bytes[0] == b'{' {
        if bytes.len() > 2 && special(bytes[1]) && bytes[2] == b'}' {
            return (Some(&text[1..2]), 3);
        }
        for (index, byte) in bytes.iter().enumerate().skip(1) {
            if *byte == b'}' {
                if index == 1 {
                    // `${}`: bad syntax, eat it.
                    return (None, 2);
                }
                return (Some(&text[1..index]), index + 1);
            }
        }
        // No closing brace: bad syntax, eat the brace.
        return (None, 1);
    }
    if special(bytes[0]) {
        return (Some(&text[0..1]), 1);
    }
    let length = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
        .count();
    if length == 0 {
        (None, 0)
    } else {
        (Some(&text[..length]), length)
    }
}

/// `GenerateFilename`: `screenshot_YYYY-MM-DD_HH-MM-SS.{png,jpg,ppm}` in local time.
pub fn generate_filename(format: Format, time: SystemTime) -> String {
    let seconds: i64 = match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(since) => since.as_secs() as i64,
        Err(before) => -(before.duration().as_secs() as i64),
    };
    let seconds = seconds as _;
    let mut tm = libc::tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: std::ptr::null(),
    };
    // SAFETY: both pointers are valid for the call; localtime_r is the reentrant form (no shared buffer).
    let converted = unsafe { libc::localtime_r(&seconds, &mut tm) };
    let local = if converted.is_null() {
        (1970, 1, 1, 0, 0, 0)
    } else {
        (
            tm.tm_year + 1900,
            (tm.tm_mon + 1) as u32,
            tm.tm_mday as u32,
            tm.tm_hour as u32,
            tm.tm_min as u32,
            tm.tm_sec as u32,
        )
    };
    filename_for(format, local)
}

/// The file name for broken-down local time (year, month 1..=12, day, hour, minute, second); `generate_filename`
/// after `localtime_r`, and the tests.
pub fn filename_for(format: Format, local: (i32, u32, u32, u32, u32, u32)) -> String {
    let (year, month, day, hour, minute, second) = local;
    format!(
        "screenshot_{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}.{}",
        format.extension()
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn lookup(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + use<> {
        let map: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |name| map.get(name).map(OsString::from)
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = crate::test_support::tmp_dir()
            .join("hyper-screenshot-paths")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn file_names() {
        assert_eq!(
            filename_for(Format::Png, (2026, 3, 4, 5, 6, 7)),
            "screenshot_2026-03-04_05-06-07.png"
        );
        assert_eq!(
            filename_for(Format::Jpeg, (2026, 12, 31, 23, 59, 58)),
            "screenshot_2026-12-31_23-59-58.jpg"
        );
        assert_eq!(
            filename_for(Format::Ppm, (1999, 1, 1, 0, 0, 0)),
            "screenshot_1999-01-01_00-00-00.ppm"
        );
        let name = generate_filename(Format::Png, SystemTime::now());
        assert!(
            name.starts_with("screenshot_") && name.ends_with(".png"),
            "{name}"
        );
        assert_eq!(name.len(), "screenshot_2026-03-04_05-06-07.png".len());
    }

    #[test]
    fn expansion() {
        let env = lookup(&[("HOME", "/users/u"), ("PICS", "Pictures"), ("A_1", "x")]);
        let expand = |path: &str| expand_path(path, &env);
        assert_eq!(expand("~").as_deref(), Some("/users/u"));
        assert_eq!(expand("~/Pics").as_deref(), Some("/users/u/Pics"));
        assert_eq!(
            expand("$HOME/Pictures").as_deref(),
            Some("/users/u/Pictures")
        );
        assert_eq!(
            expand("${HOME}/$PICS").as_deref(),
            Some("/users/u/Pictures")
        );
        assert_eq!(expand("/a/$A_1/b").as_deref(), Some("/a/x/b"));
        // filepath.Clean: the empty variable leaves no double slash.
        assert_eq!(expand("/a/$UNSET/b").as_deref(), Some("/a/b"));
        assert_eq!(expand("cost$").as_deref(), Some("cost$"));
        assert_eq!(expand("a$/b").as_deref(), Some("a$/b"));
        assert_eq!(expand("a${}b").as_deref(), Some("ab"));
        assert_eq!(expand("a${HOME").as_deref(), Some("aHOME"));
        assert_eq!(expand("x~/y").as_deref(), Some("x~/y"));
        assert_eq!(expand("~/a/./b/../c/").as_deref(), Some("/users/u/a/c"));
    }

    #[test]
    fn expansion_follows_go_order_and_needs_a_home_for_a_tilde() {
        // dux-go's ExpandPath runs os.ExpandEnv first, then the `~` of the result: a variable holding `~/x` ends in
        // the home directory, never in a directory literally named `~`.
        let env = lookup(&[("HOME", "/users/u"), ("PICS", "~/Shots")]);
        assert_eq!(
            expand_path("$PICS", &env).as_deref(),
            Some("/users/u/Shots")
        );
        // `~x` is filepath.Join(home, "x").
        assert_eq!(expand_path("~x", &env).as_deref(), Some("/users/u/x"));
        // os.UserHomeDir fails without $HOME: no path (Go returns the error), not `/Pics`.
        let homeless = lookup(&[("HOME", "")]);
        assert_eq!(expand_path("~/Pics", &homeless), None);
        assert_eq!(
            expand_path("/srv/pics", &homeless).as_deref(),
            Some("/srv/pics")
        );
        // XDGPicturesDir: a variable that does not expand falls through to user-dirs.dirs.
        let config = test_dir("homeless-config");
        std::fs::write(
            config.join("user-dirs.dirs"),
            "XDG_PICTURES_DIR=\"/srv/pics\"\n",
        )
        .unwrap();
        let env = lookup(&[
            ("XDG_PICTURES_DIR", "~/Pics"),
            ("XDG_CONFIG_HOME", config.to_str().unwrap()),
        ]);
        assert_eq!(pictures_dir(&env), Some(PathBuf::from("/srv/pics")));
        // An empty value in the file is no directory (Go's Clean would make it `.`, the working directory).
        std::fs::write(config.join("user-dirs.dirs"), "XDG_PICTURES_DIR=\"\"\n").unwrap();
        let env = lookup(&[("XDG_CONFIG_HOME", config.to_str().unwrap())]);
        assert_eq!(pictures_dir(&env), None);
    }

    #[test]
    fn clean_and_join_as_go_writes_them() {
        // Go's path/filepath documentation examples.
        for (path, cleaned) in [
            ("", "."),
            ("/", "/"),
            ("a/c", "a/c"),
            ("a//c", "a/c"),
            ("a/c/.", "a/c"),
            ("a/c/b/..", "a/c"),
            ("/../a/c", "/a/c"),
            ("/../a/b/../././/c", "/a/c"),
            ("../../a", "../../a"),
            ("a/../..", ".."),
            ("shots/", "shots"),
        ] {
            assert_eq!(clean(path), cleaned, "{path:?}");
        }
        assert_eq!(join("/shots", "x.png"), "/shots/x.png");
        assert_eq!(join("/shots/", "/etc/x.png"), "/shots/etc/x.png");
        assert_eq!(join("/shots", "a/../b.png"), "/shots/b.png");
        assert_eq!(join("/shots", "../b.png"), "/b.png");
        assert_eq!(join(".", "x.png"), "x.png");
        assert_eq!(join("", "x.png"), "x.png");
        assert_eq!(
            numbered_filename("screenshot_2026-03-04_05-06-07.png", 2),
            "screenshot_2026-03-04_05-06-07_2.png"
        );
        assert_eq!(numbered_filename("shot", 3), "shot_3");
    }

    #[test]
    fn output_dir_from_the_variable() {
        let env = lookup(&[(DIR_VARIABLE, "/custom/shots"), ("HOME", "/users/u")]);
        assert_eq!(output_dir_with(&env), PathBuf::from("/custom/shots"));
    }

    #[test]
    fn output_dir_from_xdg_pictures_dir() {
        let home = test_dir("pictures-var");
        let env = lookup(&[
            ("HOME", home.to_str().unwrap()),
            ("XDG_PICTURES_DIR", "~/Pics"),
        ]);
        let dir = output_dir_with(&env);
        assert_eq!(dir, home.join("Pics/Screenshots"));
        assert!(dir.is_dir());
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777 & !0o022,
            0o755 & !0o022
        );
    }

    #[test]
    fn output_dir_from_user_dirs() {
        let home = test_dir("user-dirs");
        let config = home.join(".config");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("user-dirs.dirs"),
            "# written by xdg-user-dirs-update\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_PICTURES_DIR=\"$HOME/Pictures\"\n",
        )
        .unwrap();
        let env = lookup(&[("HOME", home.to_str().unwrap())]);
        assert_eq!(pictures_dir(&env), Some(home.join("Pictures")));
        assert_eq!(output_dir_with(&env), home.join("Pictures/Screenshots"));
        // XDG_CONFIG_HOME wins over $HOME/.config.
        let other = test_dir("user-dirs-xdg");
        std::fs::write(
            other.join("user-dirs.dirs"),
            "XDG_PICTURES_DIR=\"/srv/pics\"\n",
        )
        .unwrap();
        let env = lookup(&[
            ("HOME", home.to_str().unwrap()),
            ("XDG_CONFIG_HOME", other.to_str().unwrap()),
        ]);
        assert_eq!(pictures_dir(&env), Some(PathBuf::from("/srv/pics")));
    }

    #[test]
    fn output_dir_without_anything() {
        let home = test_dir("nothing");
        let env = lookup(&[("HOME", home.to_str().unwrap())]);
        assert_eq!(pictures_dir(&env), None);
        assert_eq!(output_dir_with(&env), home);
        assert_eq!(output_dir_with(&lookup(&[])), PathBuf::from("."));
    }
}
