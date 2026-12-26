// Ported from hyper-shell (Apache-2.0):
//   Core/js/childProcess.js
//   tests/qml/tst_child_process.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: the optional arguments are `Option`s; the commands are `Vec<String>`; `reap_result` returns `ReapResult`.

// The long-running programs the shell starts (wlsunset for Night Light, wf-recorder for Screen record) outlive it when
// it is stopped (a restart, a crash): they are left to the init process, still tinting the screen or recording, where
// the next shell can neither see nor stop them. So each one's process id is kept in a file under
// $XDG_RUNTIME_DIR/hyper-shell while it runs (Core/PidFile.qml), and a shell starting up ends what such a file names
// before it starts its own (Hyprland gives wlr-gamma-control to one client per output, so a second wlsunset would not
// even get the screen). The file names the process id on its first line and anything the shell wants back (the
// recording's file) on the second. Pure functions, tested in tests/qml/tst_child_process.qml.

// Ends the process a file names, if it still runs the program named: $1 the file, $2 the program, $3 the signal (TERM,
// INT, ...). The file is removed in any case. A script's process runs its interpreter, so the program may be the first
// or the second word of the command line (a stand-in script). Waits up to 5 s for it to go, then prints "ended" and the
// file's second line; prints nothing when nothing was running.
pub const REAP_SCRIPT: &str = concat!(
    r#"f=$1; name=${2##*/}; sig=$3"#,
    "\n",
    r#"[ -r "$f" ] || exit 0"#,
    "\n",
    r#"pid=$(sed -n 1p "$f"); extra=$(sed -n 2p "$f")"#,
    "\n",
    r#"rm -f "$f""#,
    "\n",
    r#"case $pid in "" | *[!0-9]*) exit 0 ;; esac"#,
    "\n",
    r#"[ -r "/proc/$pid/cmdline" ] || exit 0"#,
    "\n",
    r#"words=$(tr "\000" "\n" < "/proc/$pid/cmdline" | sed -n "1,2p")"#,
    "\n",
    r#"match="#,
    "\n",
    r#"for word in $words; do [ "${word##*/}" = "$name" ] && match=1; done"#,
    "\n",
    r#"[ -n "$match" ] || exit 0"#,
    "\n",
    r#"kill -s "$sig" "$pid" 2> /dev/null || exit 0"#,
    "\n",
    r#"i=0"#,
    "\n",
    r#"while kill -0 "$pid" 2> /dev/null && [ "$i" -lt 50 ]; do sleep 0.1; i=$((i + 1)); done"#,
    "\n",
    r#"printf "ended\n%s\n" "$extra""#,
);

// Writes the file ($1) whole: the process id ($2) and the extra line ($3); an empty process id removes it.
pub const WRITE_SCRIPT: &str = concat!(
    r#"if [ -z "$2" ]; then rm -f "$1"; exit 0; fi"#,
    "\n",
    r#"mkdir -p "${1%/*}" && printf "%s\n%s\n" "$2" "$3" > "$1.tmp" && mv -f "$1.tmp" "$1""#,
);

// The file of a program's process id: <runtime dir>/hyper-shell/<name>.pid (/tmp without XDG_RUNTIME_DIR).
pub fn pid_file(runtime_dir: Option<&str>, name: &str) -> String {
    let dir = runtime_dir.filter(|dir| !dir.is_empty()).unwrap_or("/tmp");
    format!("{dir}/hyper-shell/{name}.pid")
}

pub fn reap_command(file: &str, program: &str, signal_name: Option<&str>) -> Vec<String> {
    let signal = signal_name
        .filter(|name| !name.is_empty())
        .unwrap_or("TERM");
    ["sh", "-c", REAP_SCRIPT, "sh", file, program, signal]
        .map(String::from)
        .into()
}

// Keeps `pid` (0 or less: nothing runs, the file goes) with `extra`.
pub fn write_command(file: &str, pid: f64, extra: Option<&str>) -> Vec<String> {
    let pid = if pid > 0.0 {
        crate::js::number_to_string(pid.floor())
    } else {
        String::new()
    };
    vec![
        "sh".to_string(),
        "-c".to_string(),
        WRITE_SCRIPT.to_string(),
        "sh".to_string(),
        file.to_string(),
        pid,
        extra.unwrap_or("").replace('\n', " "),
    ]
}

/// What the reaper printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReapResult {
    pub ended: bool,
    pub extra: String,
}

// What the reaper printed: {ended, extra}.
pub fn reap_result(text: Option<&str>) -> ReapResult {
    let text = text.unwrap_or("");
    let mut lines = text.split('\n');
    let first = lines.next().unwrap_or("");
    let ended = first == "ended";
    ReapResult {
        ended,
        extra: if ended {
            lines.next().unwrap_or("").to_string()
        } else {
            String::new()
        },
    }
}

#[cfg(test)]
mod tests {
    use super as child;
    use super::ReapResult;

    // The files that keep the process ids of the programs the shell starts, so that the next shell ends them.

    #[test]
    fn pid_file() {
        assert_eq!(
            child::pid_file(Some("/run/user/1000"), "wlsunset"),
            "/run/user/1000/hyper-shell/wlsunset.pid"
        );
        assert_eq!(
            child::pid_file(Some(""), "recorder"),
            "/tmp/hyper-shell/recorder.pid"
        );
        assert_eq!(
            child::pid_file(None, "recorder"),
            "/tmp/hyper-shell/recorder.pid"
        );
    }

    #[test]
    fn commands() {
        let reap = child::reap_command(
            "/r/hyper-shell/recorder.pid",
            "/usr/bin/wf-recorder",
            Some("INT"),
        );
        assert_eq!(reap[..2], ["sh", "-c"]);
        assert_eq!(
            reap[3..],
            [
                "sh",
                "/r/hyper-shell/recorder.pid",
                "/usr/bin/wf-recorder",
                "INT"
            ]
        );
        // TERM by default
        assert_eq!(
            child::reap_command("/f", "wlsunset", None).last().unwrap(),
            "TERM"
        );
        assert_eq!(
            child::write_command("/f", 4242.0, Some("/users/x/Videos/a.mp4"))[3..],
            ["sh", "/f", "4242", "/users/x/Videos/a.mp4"]
        );
        // no process: the file goes
        assert_eq!(
            child::write_command("/f", 0.0, Some("x"))[3..],
            ["sh", "/f", "", "x"]
        );
        // the extra stays one line
        assert_eq!(
            child::write_command("/f", 7.0, Some("two\nlines"))[6],
            "two lines"
        );
    }

    #[test]
    fn reap_result() {
        let result = |ended, extra: &str| ReapResult {
            ended,
            extra: extra.to_string(),
        };
        assert_eq!(child::reap_result(Some("")), result(false, ""));
        assert_eq!(
            child::reap_result(Some("ended\n/users/x/Videos/a.mp4\n")),
            result(true, "/users/x/Videos/a.mp4")
        );
        assert_eq!(child::reap_result(Some("ended\n\n")), result(true, ""));
        assert_eq!(
            child::reap_result(Some("something else\n")),
            result(false, "")
        );
    }
}
