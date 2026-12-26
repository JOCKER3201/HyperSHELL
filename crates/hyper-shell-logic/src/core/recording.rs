// Ported from hyper-shell (Apache-2.0):
//   Core/js/recording.js
//   tests/qml/tst_recording.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: `file_name` reads the local time with `localtime_r` (a JS `Date`'s getters are in the local time zone); the
// audio source is `Audio`; a saved value is an `Option<&serde_json::Value>`.

use serde_json::Value;

use crate::js::{is_space, number_to_string, trim};

// Screen record: the file name, the videos folder, the countdown label of SystemUI's ScreenRecordTile and the
// recorder's command line (wf-recorder). Pure functions, tested in tests/qml/tst_recording.qml.

// RecordingController's countdown before a recording starts (3 s, ticking every second).
pub const COUNTDOWN_SECONDS: f64 = 3.0;

/// What a recording takes its sound from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audio {
    None,
    Device,
    Microphone,
}

pub const AUDIO_SOURCES: [Audio; 3] = [Audio::None, Audio::Device, Audio::Microphone];

impl Audio {
    /// "none", "device" or "microphone", as the settings keep it.
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Device => "device",
            Self::Microphone => "microphone",
        }
    }
}

// `String(value).padStart(2, "0")`
fn pad(value: i64) -> String {
    format!("{value:02}")
}

// "Screen recording YYYY-MM-DD HH-MM-SS.mp4" at a local time (ScreenMediaRecorder names its files
// "Screen_Recording_" + date; here in words, as a file people keep).
pub fn file_name(date_ms: f64) -> String {
    // `new Date(dateMs)`'s local fields, from the C library's time zone.
    let seconds = (date_ms / 1000.0).floor() as _;
    // SAFETY: `tm` is plain data that `localtime_r` fills in; both pointers are valid for the call.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&seconds, &mut tm).is_null() {
            return "Screen recording Invalid Date.mp4".to_string();
        }
        tm
    };
    let day = format!(
        "{}-{}-{}",
        i64::from(tm.tm_year) + 1900,
        pad(i64::from(tm.tm_mon) + 1),
        pad(i64::from(tm.tm_mday))
    );
    let time = format!(
        "{}-{}-{}",
        pad(i64::from(tm.tm_hour)),
        pad(i64::from(tm.tm_min)),
        pad(i64::from(tm.tm_sec))
    );
    format!("Screen recording {day} {time}.mp4")
}

// The videos folder from the text of $XDG_CONFIG_HOME/user-dirs.dirs (XDG_VIDEOS_DIR="$HOME/Videos"), else
// $HOME/Videos. A value that is $HOME itself means none was chosen (xdg-user-dirs' convention): $HOME/Videos then too.
pub fn videos_dir(user_dirs_text: Option<&str>, home: &str) -> String {
    let fallback = format!("{home}/Videos");
    for line in user_dirs_text.unwrap_or("").split('\n') {
        let Some(value) = videos_dir_value(line) else {
            continue;
        };
        // `.replace(/^\$HOME(?=\/|$)/, home).replace(/\/+$/, "")`
        let value = match value.strip_prefix("$HOME") {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}"),
            _ => value.to_string(),
        };
        let value = value.trim_end_matches('/');
        if value.is_empty() || value == home || !value.starts_with('/') {
            return fallback;
        }
        return value.to_string();
    }
    fallback
}

// `/^\s*XDG_VIDEOS_DIR\s*=\s*"(.*)"\s*$/` of a line: the text between the quotes.
fn videos_dir_value(line: &str) -> Option<&str> {
    let rest = line
        .trim_start_matches(is_space)
        .strip_prefix("XDG_VIDEOS_DIR")?
        .trim_start_matches(is_space)
        .strip_prefix('=')?
        .trim_start_matches(is_space)
        .strip_prefix('"')?;
    // The last quote, with only white space after it; `.` does not match a line terminator.
    let at = rest.rfind('"')?;
    (trim(&rest[at + 1..]).is_empty() && !rest[..at].contains(['\r', '\u{2028}', '\u{2029}']))
        .then_some(&rest[..at])
}

// SystemUI's "%d..." while counting down (ScreenRecordTile: String.format("%d...", countdown)).
pub fn countdown_label(seconds_left: f64) -> String {
    let ceiled = seconds_left.ceil();
    let shown = if ceiled.is_nan() {
        ceiled
    } else {
        ceiled.max(0.0)
    };
    format!("{}...", number_to_string(shown))
}

// The recorder's argv: wf-recorder -o OUTPUT [--audio[=DEVICE]] -f FILE. Device audio records the monitor of the
// default output (PulseAudio's "<sink>.monitor", which PipeWire's pulse server offers too), the microphone the default
// input; `device` is that node's name, or "" for the recorder's own default.
pub fn command(
    recorder: &str,
    output: &str,
    audio: Audio,
    file: &str,
    device: &str,
) -> Vec<String> {
    let mut argv = vec![recorder.to_string()];
    if !output.is_empty() {
        argv.push("-o".to_string());
        argv.push(output.to_string());
    }
    match audio {
        Audio::Device => argv.push(if device.is_empty() {
            "--audio".to_string()
        } else {
            format!("--audio={device}.monitor")
        }),
        Audio::Microphone => argv.push(if device.is_empty() {
            "--audio".to_string()
        } else {
            format!("--audio={device}")
        }),
        Audio::None => {}
    }
    argv.push("-f".to_string());
    argv.push(file.to_string());
    argv
}

/// A saved value made whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub audio: Audio,
}

// A saved value made whole: {audio}.
pub fn normalize_options(saved: Option<&Value>) -> Options {
    let name = saved
        .and_then(|value| value.get("audio"))
        .and_then(Value::as_str);
    Options {
        audio: AUDIO_SOURCES
            .into_iter()
            .find(|audio| Some(audio.name()) == name)
            .unwrap_or(Audio::None),
    }
}

#[cfg(test)]
mod tests {
    use super as recording;
    use super::Audio;
    use serde_json::json;

    // Screen record: file name, videos folder, countdown label and wf-recorder's command line.

    // `new Date(2026, 2, 7, 9, 5, 4).getTime()`: the local time, in milliseconds.
    fn local_ms(year: i32, month: i32, day: i32, hours: i32, minutes: i32, seconds: i32) -> f64 {
        // SAFETY: `tm` is plain data that `mktime` reads and normalizes; the pointer is valid for the call.
        let seconds = unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            tm.tm_year = year - 1900;
            tm.tm_mon = month;
            tm.tm_mday = day;
            tm.tm_hour = hours;
            tm.tm_min = minutes;
            tm.tm_sec = seconds;
            tm.tm_isdst = -1;
            libc::mktime(&mut tm)
        };
        seconds as f64 * 1000.0
    }

    #[test]
    fn file_name() {
        let ms = local_ms(2026, 2, 7, 9, 5, 4);
        assert_eq!(
            recording::file_name(ms),
            "Screen recording 2026-03-07 09-05-04.mp4"
        );
    }

    #[test]
    fn videos_dir() {
        let dirs =
            "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_VIDEOS_DIR=\"$HOME/Movies\"\n";
        assert_eq!(
            recording::videos_dir(Some(dirs), "/users/user"),
            "/users/user/Movies"
        );
        assert_eq!(
            recording::videos_dir(Some("XDG_VIDEOS_DIR=\"/data/clips/\""), "/users/user"),
            "/data/clips"
        );
        // $HOME itself means the folder is not set.
        assert_eq!(
            recording::videos_dir(Some("XDG_VIDEOS_DIR=\"$HOME/\""), "/users/user"),
            "/users/user/Videos"
        );
        assert_eq!(
            recording::videos_dir(Some(""), "/users/user"),
            "/users/user/Videos"
        );
        assert_eq!(
            recording::videos_dir(None, "/users/user"),
            "/users/user/Videos"
        );
    }

    #[test]
    fn countdown_label() {
        assert_eq!(recording::countdown_label(3.0), "3...");
        assert_eq!(recording::countdown_label(1.0), "1...");
        assert_eq!(recording::countdown_label(0.4), "1...");
    }

    #[test]
    fn command() {
        assert_eq!(
            recording::command("wf-recorder", "eDP-1", Audio::None, "/v/a.mp4", ""),
            ["wf-recorder", "-o", "eDP-1", "-f", "/v/a.mp4"]
        );
        assert_eq!(
            recording::command("wf-recorder", "", Audio::None, "/v/a.mp4", ""),
            ["wf-recorder", "-f", "/v/a.mp4"]
        );
        assert_eq!(
            recording::command(
                "wf-recorder",
                "DP-1",
                Audio::Device,
                "/v/a.mp4",
                "alsa_output.speakers"
            ),
            [
                "wf-recorder",
                "-o",
                "DP-1",
                "--audio=alsa_output.speakers.monitor",
                "-f",
                "/v/a.mp4"
            ]
        );
        assert_eq!(
            recording::command(
                "wf-recorder",
                "DP-1",
                Audio::Microphone,
                "/v/a.mp4",
                "alsa_input.mic"
            ),
            [
                "wf-recorder",
                "-o",
                "DP-1",
                "--audio=alsa_input.mic",
                "-f",
                "/v/a.mp4"
            ]
        );
        assert_eq!(
            recording::command("wf-recorder", "DP-1", Audio::Microphone, "/v/a.mp4", ""),
            ["wf-recorder", "-o", "DP-1", "--audio", "-f", "/v/a.mp4"]
        );
    }

    #[test]
    fn normalize_options() {
        assert_eq!(recording::normalize_options(None).audio, Audio::None);
        assert_eq!(
            recording::normalize_options(Some(&json!({ "audio": "device" }))).audio,
            Audio::Device
        );
        assert_eq!(
            recording::normalize_options(Some(&json!({ "audio": "loud" }))).audio,
            Audio::None
        );
    }
}
