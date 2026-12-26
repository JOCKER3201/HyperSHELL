// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/clipboard/clipboard.go (FileOffers, the forked server and its ready byte)
//   core/cmd/dms/commands_clipboard.go (copyFileToClipboard)
//   core/cmd/dms/commands_screenshot.go (copyImageToClipboard)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the server is this program re-executed as `clipboard-serve` (detached, its own session) with the offers on its
// stdin, serving through hypertk-svc-wayland's DataControl on a bare Wayland connection (no App); no DMS server is
// tried first. The file URI is escaped as Go's `url.URL{Scheme: "file", Path}.String()` does (RFC 3986 path
// characters, written from Go's net/url documentation).
//
// Owner: app-screenshot.

use std::cell::{Cell, RefCell};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

use hypertk::core::{EventLoop, Interest};
use hypertk::protocols::GlobalList;
use hypertk::protocols::wayland::{CcWlSeat, WL_SEAT_INTERFACE};
use hypertk::wayland_client::Connection;
use hypertk_svc_desktop::{Process, ProcessBuilder, StdioMode};
use hypertk_svc_wayland::{DataControl, SelectionData, SelectionKind};

/// How long `copy` waits for the child's `ready` line.
pub const READY_TIMEOUT: Duration = Duration::from_secs(5);

/// The line the child writes once it owns the selection.
const READY: &str = "ready";

/// The image type of a file's bytes (`image.DecodeConfig`'s format), from its signature.
fn image_type(data: &[u8]) -> Option<&'static str> {
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
    if data.starts_with(PNG) {
        Some("image/png")
    } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else {
        None
    }
}

/// `FileOffers`: `x-special/gnome-copied-files`, `text/uri-list`, `text/plain`, then the image type of `data` when
/// it is a PNG or JPEG. `path` is absolute.
pub fn file_offers(path: &Path, data: &[u8]) -> SelectionData {
    let uri = file_uri(path);
    let text = path.to_string_lossy();
    let mut offers = SelectionData::new()
        .with(
            "x-special/gnome-copied-files",
            format!("copy\n{uri}").into_bytes(),
        )
        .with("text/uri-list", format!("{uri}\r\n").into_bytes())
        .with("text/plain", text.as_bytes().to_vec());
    if let Some(mime) = image_type(data) {
        offers = offers.with(mime, data.to_vec());
    }
    offers
}

/// `file://` + the path escaped as Go's `url.URL{Scheme: "file", Path}.String()` does.
pub fn file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        let keep = byte.is_ascii_alphanumeric() || b"-_.~/;:@&=+$,".contains(&byte);
        if keep {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// The stdin framing: per offer a `u32` LE MIME length, the MIME, a `u64` LE data length, the data.
pub fn encode_offers(data: &SelectionData) -> Vec<u8> {
    let mut out = Vec::new();
    for (mime, bytes) in &data.entries {
        out.extend_from_slice(&(mime.len() as u32).to_le_bytes());
        out.extend_from_slice(mime.as_bytes());
        out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        out.extend_from_slice(bytes);
    }
    out
}

/// The framing read back (EOF ends; a truncated record is an error).
pub fn decode_offers(bytes: &[u8]) -> io::Result<SelectionData> {
    let truncated = || io::Error::new(io::ErrorKind::UnexpectedEof, "a truncated clipboard offer");
    let mut data = SelectionData::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (length, tail) = rest.split_first_chunk::<4>().ok_or_else(truncated)?;
        let length = u32::from_le_bytes(*length) as usize;
        if tail.len() < length {
            return Err(truncated());
        }
        let (mime, tail) = tail.split_at(length);
        let mime = std::str::from_utf8(mime).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "a MIME type that is not UTF-8")
        })?;
        let (length, tail) = tail.split_first_chunk::<8>().ok_or_else(truncated)?;
        let length = usize::try_from(u64::from_le_bytes(*length)).map_err(|_| truncated())?;
        if tail.len() < length {
            return Err(truncated());
        }
        let (payload, tail) = tail.split_at(length);
        data = data.with(mime, payload.to_vec());
        rest = tail;
    }
    Ok(data)
}

/// Hands `data` to a detached `hyper-screenshot clipboard-serve` and waits for its `ready` line
/// ([`READY_TIMEOUT`]).
pub fn copy(data: &SelectionData) -> io::Result<()> {
    if data.entries.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "no offers to serve",
        ));
    }
    let program = std::env::current_exe()?;
    let (event_loop, _own_loop) = match EventLoop::current() {
        Some(event_loop) => (event_loop, None),
        None => {
            let event_loop = EventLoop::new()?;
            (event_loop.clone(), Some(event_loop))
        }
    };
    let mut builder = ProcessBuilder::new([program.into_os_string(), "clipboard-serve".into()]);
    builder.stdin = StdioMode::Pipe;
    builder.stdout = StdioMode::Pipe;
    builder.stderr = StdioMode::Null;
    builder.new_session = true;
    let process = Process::spawn(&event_loop, builder)?;
    let ready = Rc::new(Cell::new(false));
    let lines = Rc::new(RefCell::new(Vec::<String>::new()));
    {
        let (ready, lines) = (ready.clone(), lines.clone());
        process.on_stdout_line(move |line| {
            if line == READY {
                ready.set(true);
            } else {
                lines.borrow_mut().push(line.to_owned());
            }
        });
    }
    let exited = Rc::new(Cell::new(false));
    {
        let exited = exited.clone();
        process.on_exit(move |_| exited.set(true));
    }
    process.write_stdin(&encode_offers(data))?;
    process.close_stdin();
    let deadline = Instant::now() + READY_TIMEOUT;
    let waited = event_loop.block_on(async {
        loop {
            if ready.get() || exited.get() || Instant::now() >= deadline {
                return;
            }
            hypertk::core::sleep(Duration::from_millis(5)).await;
        }
    });
    waited?;
    if ready.get() {
        process.detach();
        return Ok(());
    }
    let reason = if exited.get() {
        "EOF".to_owned()
    } else if let Some(line) = lines.borrow().first() {
        format!("unexpected answer {line:?}")
    } else {
        "timed out".to_owned()
    };
    Err(io::Error::other(format!(
        "waiting for clipboard ready: {reason}"
    )))
}

/// `copyFileToClipboard`: the file's offers (the path made absolute).
pub fn copy_file(path: &Path) -> io::Result<()> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let data = std::fs::read(&path)
        .map_err(|error| io::Error::new(error.kind(), format!("read file: {error}")))?;
    copy(&file_offers(&path, &data))
}

/// The hidden `clipboard-serve` command: reads the offers from stdin, sets the clipboard selection, writes
/// `ready\n`, serves until the selection is replaced or the connection ends.
pub fn serve_main() -> ExitCode {
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("clipboard: serve: {error}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> io::Result<()> {
    let mut bytes = Vec::new();
    io::stdin()
        .read_to_end(&mut bytes)
        .map_err(|error| io::Error::new(error.kind(), format!("read source: {error}")))?;
    let offers = decode_offers(&bytes)?;
    drop(bytes);
    if offers.entries.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "no offers to serve",
        ));
    }
    let event_loop = EventLoop::new()?;
    let conn = Connection::connect(None)?;
    let globals = GlobalList::new(&conn)?;
    let _wayland = event_loop.add_source(
        conn.get_fd(),
        Interest::READABLE,
        hypertk::WaylandSource::new(conn.clone()),
    )?;
    let seat = CcWlSeat::new(
        globals
            .bind(&WL_SEAT_INTERFACE, 1..=9)
            .map_err(|error| io::Error::new(io::ErrorKind::NotFound, error.to_string()))?,
    );
    let control = DataControl::new(&conn, &globals, &seat)
        .map_err(|error| io::Error::other(error.to_string()))?;
    control
        .set_selection(SelectionKind::Clipboard, offers)
        .map_err(|error| io::Error::other(format!("set selection: {error}")))?;
    conn.roundtrip()?;
    {
        let mut stdout = io::stdout().lock();
        stdout.write_all(format!("{READY}\n").as_bytes())?;
        stdout.flush()?;
    }
    // Serve until another client takes the selection or the compositor ends the device or the connection.
    let served = event_loop.block_on(async {
        while control.owns_selection(SelectionKind::Clipboard) && !control.is_finished() {
            hypertk::core::sleep(Duration::from_millis(100)).await;
        }
    });
    match served {
        Ok(()) => Ok(()),
        // The connection ended (or SIGTERM): nothing left to serve.
        Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(data: &SelectionData) -> Vec<(String, Vec<u8>)> {
        data.entries
            .iter()
            .map(|(mime, bytes)| (mime.clone(), bytes.to_vec()))
            .collect()
    }

    // clipboard_test.go TestFileOffers.
    #[test]
    fn offers_of_a_png_and_a_text_file() {
        let png = crate::encode::encode_png(
            &hypertk::image::Pixmap {
                width: 2,
                height: 2,
                data: [0, 0, 0, 255].repeat(4),
            },
            None,
        )
        .unwrap();
        assert_eq!(
            entries(&file_offers(Path::new("/exported/shot.png"), &png)),
            vec![
                (
                    "x-special/gnome-copied-files".to_owned(),
                    b"copy\nfile:///exported/shot.png".to_vec()
                ),
                (
                    "text/uri-list".to_owned(),
                    b"file:///exported/shot.png\r\n".to_vec()
                ),
                ("text/plain".to_owned(), b"/exported/shot.png".to_vec()),
                ("image/png".to_owned(), png.clone()),
            ]
        );
        assert_eq!(
            entries(&file_offers(Path::new("/tmp/my notes#.txt"), b"hello")),
            vec![
                (
                    "x-special/gnome-copied-files".to_owned(),
                    b"copy\nfile:///tmp/my%20notes%23.txt".to_vec()
                ),
                (
                    "text/uri-list".to_owned(),
                    b"file:///tmp/my%20notes%23.txt\r\n".to_vec()
                ),
                ("text/plain".to_owned(), b"/tmp/my notes#.txt".to_vec()),
            ]
        );
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 0x10];
        assert_eq!(file_offers(Path::new("/a.jpg"), &jpeg).entries.len(), 4);
        assert_eq!(
            file_offers(Path::new("/a.jpg"), &jpeg).entries[3].0,
            "image/jpeg"
        );
    }

    #[test]
    fn uri_escapes() {
        assert_eq!(
            file_uri(Path::new("/tmp/a b#.png")),
            "file:///tmp/a%20b%23.png"
        );
        // Go's encodePath keeps RFC 3986's unreserved characters and /;:@&=+$, and escapes the rest.
        assert_eq!(
            file_uri(Path::new("/x/A-z_0.9~;:@&=+$,/?%\u{e9}'\"")),
            "file:///x/A-z_0.9~;:@&=+$,/%3F%25%C3%A9%27%22"
        );
    }

    #[test]
    fn framing_round_trip() {
        let data = SelectionData::new()
            .with("image/png", vec![1, 2, 3])
            .with("text/plain", Vec::new())
            .with("x-special/gnome-copied-files", b"copy\nfile:///a".to_vec());
        let bytes = encode_offers(&data);
        assert_eq!(&bytes[..4], &9u32.to_le_bytes());
        assert_eq!(&bytes[4..13], b"image/png");
        assert_eq!(&bytes[13..21], &3u64.to_le_bytes());
        assert_eq!(decode_offers(&bytes).unwrap(), data);
        assert_eq!(decode_offers(&[]).unwrap(), SelectionData::new());
        for cut in 1..bytes.len() {
            if cut == 24 {
                // The end of the first record: a valid prefix.
                assert!(decode_offers(&bytes[..cut]).is_ok());
                continue;
            }
            let result = decode_offers(&bytes[..cut]);
            assert!(
                result.is_err() || cut == 24 + 4 + 10 + 8,
                "cut at {cut} gave {result:?}"
            );
        }
        assert_eq!(
            entries(&SelectionData::text("#FF8040"))[0],
            ("text/plain;charset=utf-8".to_owned(), b"#FF8040".to_vec())
        );
    }
}
