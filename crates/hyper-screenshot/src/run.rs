// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/cmd/dms/commands_screenshot.go (runScreenshot, screenshotMetadata, writeScreenshotJSON, exitScreenshotError,
//   formatMime, runScreenshotList, transformName)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the run returns an exit code instead of calling os.Exit; the metadata is written as Go's json.Encoder writes
// it (field order, omitempty, Go's number form, HTML escapes).
//
// Owner: app-screenshot.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::SystemTime;

use hypertk_svc_wayland::SelectionData;

use crate::config::{Config, Format, Mode};
use crate::session::Session;

/// `screenshotMetadata`.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Metadata {
    /// `success`, `aborted` or `error`.
    pub status: String,
    pub path: String,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: i32,
    pub height: i32,
    pub scale: f64,
    pub mime: String,
    pub error: String,
}

/// A JSON string as Go's `json.Encoder` (HTML escaping on) writes it.
fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A float64 as Go's encoding/json writes it (the shortest representation; exponent form outside 1e-6..1e21).
fn json_number(value: f64) -> String {
    let magnitude = value.abs();
    if magnitude != 0.0 && !(1e-6..1e21).contains(&magnitude) {
        // Go: strconv's 'e' format with a two-digit exponent at least ("1e-07", "1e+21").
        let text = format!("{value:e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        let (sign, digits) = match exponent.strip_prefix('-') {
            Some(digits) => ('-', digits),
            None => ('+', exponent),
        };
        return format!("{mantissa}e{sign}{digits:0>2}");
    }
    format!("{value}")
}

impl Metadata {
    /// One line as Go's `json.Encoder` writes the struct: fields in declaration order, empty ones omitted, numbers in
    /// Go's form (`1`, `1.5`), `<` `>` `&` escaped as `\u003c` `\u003e` `\u0026`, a trailing `\n`.
    pub fn to_json_line(&self) -> String {
        let mut fields = vec![format!("\"status\":{}", json_string(&self.status))];
        if !self.path.is_empty() {
            fields.push(format!("\"path\":{}", json_string(&self.path)));
        }
        if let Some(x) = self.x {
            fields.push(format!("\"x\":{x}"));
        }
        if let Some(y) = self.y {
            fields.push(format!("\"y\":{y}"));
        }
        if self.width != 0 {
            fields.push(format!("\"width\":{}", self.width));
        }
        if self.height != 0 {
            fields.push(format!("\"height\":{}", self.height));
        }
        if self.scale != 0.0 {
            fields.push(format!("\"scale\":{}", json_number(self.scale)));
        }
        if !self.mime.is_empty() {
            fields.push(format!("\"mime\":{}", json_string(&self.mime)));
        }
        if !self.error.is_empty() {
            fields.push(format!("\"error\":{}", json_string(&self.error)));
        }
        format!("{{{}}}\n", fields.join(","))
    }
}

/// `writeScreenshotJSON`.
fn write_json(meta: &Metadata) {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(meta.to_json_line().as_bytes());
    let _ = stdout.flush();
}

/// `exitScreenshotError`: the error as JSON or `Error{context}: {error}` on stderr; exit 1.
fn exit_error(json: bool, context: &str, error: &str) -> ExitCode {
    if json {
        write_json(&Metadata {
            status: "error".into(),
            error: error.to_owned(),
            ..Metadata::default()
        });
    } else {
        eprintln!("Error{context}: {error}");
    }
    ExitCode::FAILURE
}

/// `runScreenshot`'s checks before anything opens; the error line.
pub(crate) fn combination_error(config: &Config, json: bool) -> Option<&'static str> {
    if json && config.stdout {
        return Some("Error: --json cannot be combined with --stdout");
    }
    if config.geometry {
        if config.stdout {
            return Some("Error: --geometry cannot be combined with --stdout");
        }
        if config.mode == Mode::Scroll {
            return Some("Error: --geometry cannot be combined with scroll mode");
        }
    }
    None
}

/// `runScreenshot`: the combination checks, the capture, then stdout, file, clipboard, JSON and notification in
/// DMS's order (docs/SCREENSHOT.md section 4).
pub fn run(config: Config, json: bool) -> ExitCode {
    let mut config = config;
    if let Some(line) = combination_error(&config, json) {
        eprintln!("{line}");
        return ExitCode::FAILURE;
    }
    if matches!(config.mode, Mode::Region | Mode::Scroll) && config.snap_targets.is_empty() {
        config.snap_targets = crate::shell_ipc::snap_targets();
    }
    let session = match Session::open() {
        Ok(session) => session,
        Err(error) => return exit_error(json, "", &error),
    };
    let result = match crate::capture::capture(&session, &config) {
        Ok(result) => result,
        Err(error) => return exit_error(json, "", &error),
    };
    let Some(result) = result else {
        if json {
            write_json(&Metadata {
                status: "aborted".into(),
                error: "User cancelled selection".into(),
                ..Metadata::default()
            });
        }
        return if config.geometry {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        };
    };
    if config.geometry {
        if json {
            write_json(&Metadata {
                status: "success".into(),
                x: Some(result.region.x),
                y: Some(result.region.y),
                width: result.region.width,
                height: result.region.height,
                ..Metadata::default()
            });
        } else {
            println!("{}", result.region.geometry_string());
        }
        return ExitCode::SUCCESS;
    }
    // `ssStdout`, the flag as given: Ctrl+C in the selector turns `config.stdout` off below.
    let image_to_stdout = config.stdout;
    if result.copy_only {
        config.save_file = false;
        config.clipboard = true;
        config.stdout = false;
    }
    if config.stdout {
        let encoded = match config.format {
            Format::Jpeg => crate::encode::encode_jpeg(&result.pixmap, config.quality),
            _ => crate::encode::encode_png(&result.pixmap, result.cicp),
        };
        let written = encoded.and_then(|bytes| {
            let mut stdout = std::io::stdout().lock();
            stdout.write_all(&bytes)?;
            stdout.flush()
        });
        return match written {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => exit_error(json, " writing to stdout", &error.to_string()),
        };
    }

    let mut file_path = String::new();
    let mut saved: Option<PathBuf> = None;
    if config.save_file {
        let dir = if config.output_dir.is_empty() {
            crate::paths::output_dir()
        } else {
            PathBuf::from(&config.output_dir)
        };
        let path = match save_file(
            &result.pixmap,
            result.cicp,
            &config,
            &dir,
            SystemTime::now(),
        ) {
            Ok(path) => path,
            Err(error) => return exit_error(json, " writing file", &error.to_string()),
        };
        file_path = path.to_string_lossy().into_owned();
        if !json {
            println!("{file_path}");
        }
        saved = Some(path);
    }

    if config.clipboard {
        let copied = match saved.as_deref() {
            Some(path) if config.format != Format::Ppm => crate::clipboard::copy_file(path),
            _ => {
                let (mime, encoded) = match config.format {
                    Format::Jpeg => (
                        "image/jpeg",
                        crate::encode::encode_jpeg(&result.pixmap, config.quality),
                    ),
                    _ => (
                        "image/png",
                        crate::encode::encode_png(&result.pixmap, result.cicp),
                    ),
                };
                encoded.and_then(|bytes| {
                    crate::clipboard::copy(&SelectionData::new().with(mime, bytes))
                })
            }
        };
        if let Err(error) = copied {
            return exit_error(json, " copying to clipboard", &error.to_string());
        }
        if !json && !config.save_file {
            report_copied(
                &mut std::io::stdout().lock(),
                &mut std::io::stderr().lock(),
                image_to_stdout,
            );
        }
    }

    if json {
        if result.copy_only {
            write_json(&Metadata {
                status: "aborted".into(),
                error: "User copied to clipboard".into(),
                ..Metadata::default()
            });
        } else {
            write_json(&Metadata {
                status: "success".into(),
                path: file_path.clone(),
                width: result.pixmap.width as i32,
                height: result.pixmap.height as i32,
                scale: if result.scale <= 0.0 {
                    1.0
                } else {
                    result.scale
                },
                mime: config.format.mime().into(),
                ..Metadata::default()
            });
        }
    }

    if config.notify {
        let (image_data, width, height) = crate::encode::thumbnail_rgba(&result.pixmap, 640);
        let id = crate::notify::send(&crate::notify::NotifyResult {
            file_path: file_path.clone(),
            clipboard: config.clipboard,
            image_data,
            width,
            height,
        });
        crate::notify::spawn_action_listener(id, &file_path);
    }
    ExitCode::SUCCESS
}

/// Tries before a generated file name gives up (`screenshot_…_2.png` … `_N.png`).
const NUMBERED_NAMES: u32 = 1000;

/// The file step of `runScreenshot`: the image written to `filepath.Join(dir, name)` (Go's join: `--filename
/// /x/y.png` lands in `dir/x/y.png`, as DMS writes it), its path. An explicit `--filename` replaces an existing file
/// as DMS's `os.Create` does; a generated name never replaces one: when that second's name is taken (two captures in
/// one second), `screenshot_…_2.png`, `_3`, … is used.
pub(crate) fn save_file(
    pixmap: &hypertk::image::Pixmap,
    cicp: Option<crate::encode::Cicp>,
    config: &Config,
    dir: &std::path::Path,
    now: SystemTime,
) -> std::io::Result<PathBuf> {
    if !config.filename.is_empty() {
        let path = crate::paths::join_path(dir, &config.filename);
        crate::encode::write_to_file(pixmap, &path, config.format, config.quality, cicp)?;
        return Ok(path);
    }
    let bytes = crate::encode::encode(pixmap, config.format, config.quality, cicp)?;
    let name = crate::paths::generate_filename(config.format, now);
    for n in 1..=NUMBERED_NAMES {
        let candidate = if n == 1 {
            name.clone()
        } else {
            crate::paths::numbered_filename(&name, n)
        };
        let path = crate::paths::join_path(dir, &candidate);
        if crate::encode::write_atomically_new(&path, &bytes)? {
            return Ok(path);
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        format!("every file name for {name} is taken"),
    ))
}

/// `Copied to clipboard` when no file was saved: on stderr when the image was asked for on stdout (`--stdout` and
/// Ctrl+C in the selector: stdout is the image's channel, as DMS writes it), else on stdout.
fn report_copied<'a>(stdout: &'a mut dyn Write, stderr: &'a mut dyn Write, image_to_stdout: bool) {
    let stream = if image_to_stdout { stderr } else { stdout };
    let _ = stream
        .write_all(b"Copied to clipboard\n")
        .and_then(|()| stream.flush());
}

/// `runScreenshotList`: one `NAME: WxH+X+Y scale=S transform=T` line per output.
pub fn run_list() -> ExitCode {
    let session = match Session::open() {
        Ok(session) => session,
        Err(error) => {
            eprintln!("Error: {error}");
            return ExitCode::FAILURE;
        }
    };
    for output in crate::capture::list_outputs(&session) {
        println!(
            "{}",
            list_line(
                &output.name,
                (output.width, output.height, output.x, output.y),
                output.scale,
                output.transform
            )
        );
    }
    ExitCode::SUCCESS
}

/// One line of `list`.
pub(crate) fn list_line(
    name: &str,
    (w, h, x, y): (i32, i32, i32, i32),
    scale: f64,
    transform: i32,
) -> String {
    let scale = if scale == scale.trunc() {
        format!("{}", scale as i64)
    } else {
        format!("{scale:.2}")
    };
    format!(
        "{name}: {w}x{h}+{x}+{y} scale={scale} transform={}",
        transform_name(transform)
    )
}

/// `transformName`.
pub fn transform_name(transform: i32) -> String {
    match transform {
        0 => "normal".to_owned(),
        1 => "90".to_owned(),
        2 => "180".to_owned(),
        3 => "270".to_owned(),
        4 => "flipped".to_owned(),
        5 => "flipped-90".to_owned(),
        6 => "flipped-180".to_owned(),
        7 => "flipped-270".to_owned(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let dir = crate::test_support::tmp_dir()
            .join("hyper-screenshot-run")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn pixmap(value: u8) -> hypertk::image::Pixmap {
        hypertk::image::Pixmap {
            width: 2,
            height: 2,
            data: [value, value, value, 255].repeat(4),
        }
    }

    #[test]
    fn an_absolute_filename_stays_in_the_directory() {
        // commands_screenshot.go: filePath = filepath.Join(outputDir, filename); Go's Join keeps `/x/y.png` under
        // the directory (Path::join would write /x/y.png itself).
        let dir = test_dir("absolute-name");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let config = Config {
            filename: "/sub/./a.png".into(),
            ..Config::default()
        };
        let path = save_file(&pixmap(10), None, &config, &dir, SystemTime::now()).unwrap();
        assert_eq!(path, dir.join("sub/a.png"));
        assert!(path.is_file());
        // An explicit name replaces the file it names, as DMS's os.Create does.
        let again = save_file(&pixmap(20), None, &config, &dir, SystemTime::now()).unwrap();
        assert_eq!(again, path);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            crate::encode::encode_png(&pixmap(20), None).unwrap()
        );
    }

    #[test]
    fn a_generated_name_never_replaces_an_earlier_capture() {
        // Two captures in the same second get the same generated name; the second must not destroy the first.
        let dir = test_dir("generated-name");
        let config = Config::default();
        let now = SystemTime::now();
        let first = save_file(&pixmap(10), None, &config, &dir, now).unwrap();
        let second = save_file(&pixmap(20), None, &config, &dir, now).unwrap();
        let third = save_file(&pixmap(30), None, &config, &dir, now).unwrap();
        let name = crate::paths::generate_filename(config.format, now);
        assert_eq!(first, dir.join(&name));
        assert_eq!(second, dir.join(crate::paths::numbered_filename(&name, 2)));
        assert_eq!(third, dir.join(crate::paths::numbered_filename(&name, 3)));
        for (path, value) in [(&first, 10), (&second, 20), (&third, 30)] {
            assert_eq!(
                std::fs::read(path).unwrap(),
                crate::encode::encode_png(&pixmap(value), None).unwrap(),
                "{}",
                path.display()
            );
        }
        // No temporary file is left behind.
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 3, "{names:?}");
        // A dangling symbolic link holding the name is not followed or replaced either.
        let linked = test_dir("generated-name-link");
        std::os::unix::fs::symlink(linked.join("elsewhere.png"), linked.join(&name)).unwrap();
        let path = save_file(&pixmap(40), None, &config, &linked, now).unwrap();
        assert_eq!(path, linked.join(crate::paths::numbered_filename(&name, 2)));
        assert!(!linked.join("elsewhere.png").exists());
    }

    #[test]
    fn copied_to_clipboard_keeps_off_an_image_stdout() {
        // runScreenshot: with --stdout (and Ctrl+C in the selector) the notice goes to stderr.
        let (mut out, mut err) = (Vec::new(), Vec::new());
        report_copied(&mut out, &mut err, true);
        assert!(out.is_empty());
        assert_eq!(err, b"Copied to clipboard\n");
        let (mut out, mut err) = (Vec::new(), Vec::new());
        report_copied(&mut out, &mut err, false);
        assert_eq!(out, b"Copied to clipboard\n");
        assert!(err.is_empty());
    }

    #[test]
    fn metadata_lines() {
        let success = Metadata {
            status: "success".into(),
            path: "/srv/shots/a&b<c>.png".into(),
            width: 1920,
            height: 1080,
            scale: 1.0,
            mime: "image/png".into(),
            ..Metadata::default()
        };
        assert_eq!(
            success.to_json_line(),
            "{\"status\":\"success\",\"path\":\"/srv/shots/a\\u0026b\\u003cc\\u003e.png\",\"width\":1920,\"height\":1080,\"scale\":1,\"mime\":\"image/png\"}\n"
        );
        let scaled = Metadata {
            status: "success".into(),
            width: 10,
            height: 20,
            scale: 1.5,
            mime: "image/jpeg".into(),
            ..Metadata::default()
        };
        assert_eq!(
            scaled.to_json_line(),
            "{\"status\":\"success\",\"width\":10,\"height\":20,\"scale\":1.5,\"mime\":\"image/jpeg\"}\n"
        );
        let aborted = Metadata {
            status: "aborted".into(),
            error: "User cancelled selection".into(),
            ..Metadata::default()
        };
        assert_eq!(
            aborted.to_json_line(),
            "{\"status\":\"aborted\",\"error\":\"User cancelled selection\"}\n"
        );
        let error = Metadata {
            status: "error".into(),
            error: "no active window \"x\"\n".into(),
            ..Metadata::default()
        };
        assert_eq!(
            error.to_json_line(),
            "{\"status\":\"error\",\"error\":\"no active window \\\"x\\\"\\n\"}\n"
        );
        // A geometry: x and y even when 0, width and height omitted when 0.
        let geometry = Metadata {
            status: "success".into(),
            x: Some(0),
            y: Some(-5),
            width: 200,
            height: 0,
            ..Metadata::default()
        };
        assert_eq!(
            geometry.to_json_line(),
            "{\"status\":\"success\",\"x\":0,\"y\":-5,\"width\":200}\n"
        );
    }

    #[test]
    fn go_numbers() {
        assert_eq!(json_number(1.0), "1");
        assert_eq!(json_number(1.25), "1.25");
        assert_eq!(json_number(2.0 / 3.0), "0.6666666666666666");
        assert_eq!(json_number(1e21), "1e+21");
        assert_eq!(json_number(1e-7), "1e-07");
        assert_eq!(json_string("\u{1}\u{8}\u{2028}"), "\"\\u0001\\b\\u2028\"");
    }

    #[test]
    fn combinations() {
        let config = |stdout: bool, geometry: bool, mode: Mode| Config {
            stdout,
            geometry,
            mode,
            ..Config::default()
        };
        assert_eq!(
            combination_error(&config(true, false, Mode::Region), true),
            Some("Error: --json cannot be combined with --stdout")
        );
        assert_eq!(
            combination_error(&config(true, true, Mode::Region), false),
            Some("Error: --geometry cannot be combined with --stdout")
        );
        assert_eq!(
            combination_error(&config(false, true, Mode::Scroll), false),
            Some("Error: --geometry cannot be combined with scroll mode")
        );
        assert_eq!(
            combination_error(&config(true, false, Mode::FullScreen), false),
            None
        );
        assert_eq!(
            combination_error(&config(false, true, Mode::Window), true),
            None
        );
    }

    #[test]
    fn list_lines() {
        assert_eq!(
            list_line("HTK-1", (1280, 720, 0, 0), 1.0, 0),
            "HTK-1: 1280x720+0+0 scale=1 transform=normal"
        );
        assert_eq!(
            list_line("HTK-2", (1280, 720, 1280, 0), 1.5, 1),
            "HTK-2: 1280x720+1280+0 scale=1.50 transform=90"
        );
        assert_eq!(transform_name(7), "flipped-270");
        assert_eq!(transform_name(9), "9");
    }
}
