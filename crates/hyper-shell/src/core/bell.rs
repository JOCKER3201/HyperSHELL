//! hyper-shell, no QML counterpart: the bell, HyperWM's `Event::BellSound` played through the shell's audio
//! (docs/SHELL-P7.md section 7.7; unit shell-media).
//!
//! HyperWM asks for the bell instead of libcanberra: [`BellSound::File`] names a sound file, [`BellSound::Default`] the
//! XDG sound theme's bell (the freedesktop sound theme specification: the theme's `index.theme`, its `Inherits`, the
//! `stereo` directory first, `.disabled` for a sound the theme turns off, and the event name shortened at its last dash
//! until a file is found: `bell-window-system`, `bell-window`, `bell`). The file is played by a [`Player`]: the shell's
//! PipeWire playback, which needs a decoder for the file's format. The workspace has none yet (no audio decoder is in
//! `Cargo.lock`, and hypertk-pipewire has no playback stream), so the shell's player supports no format: the bell then
//! logs once, at info, that it stays silent, and does nothing else. Nothing here blocks: a [`Player`] starts playing
//! and returns.
//!
//! Owner: shell-media.

use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use hypertk::core::subscription::Subscription;
use hypertk::embedded::contract::Event;
use hypertk::embedded::contract::bell::BellSound;
use hypertk::embedded::services::{Change, Compositor};

/// The sound theme the bell is looked up in first; every theme falls back to it.
const DEFAULT_THEME: &str = "freedesktop";
/// The event names of the default bell, from the specific to the general: the sound theme specification's name for a
/// window system bell, then the plain `bell` many themes ship.
const BELL_EVENTS: [&str; 2] = ["bell-window-system", "bell"];
/// The file extensions of a sound, in the order the specification prefers them (`.disabled` first: it turns the sound
/// off).
const EXTENSIONS: [&str; 5] = ["disabled", "oga", "ogg", "wav", "flac"];

/// How long a theme lookup is kept: a bell rung in a loop does not scan the theme directories every time, and a theme
/// changed on disk is noticed within this time.
const LOOKUP_TTL: Duration = Duration::from_secs(30);
/// The formats of a sound theme's files (`Format::Other` is no sound file).
const THEME_FORMATS: [Format; 3] = [Format::Vorbis, Format::Wav, Format::Flac];

/// What a sound file is, from its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Ogg Vorbis (`.oga`, `.ogg`): what the freedesktop theme ships.
    Vorbis,
    /// RIFF/WAVE (`.wav`).
    Wav,
    /// FLAC (`.flac`).
    Flac,
    /// Anything else.
    Other,
}

impl Format {
    /// The format a file name says (the extension, in any case).
    pub fn of(path: &Path) -> Format {
        let extension = path
            .extension()
            .and_then(OsStr::to_str)
            .map(str::to_ascii_lowercase);
        match extension.as_deref() {
            Some("oga" | "ogg") => Format::Vorbis,
            Some("wav") => Format::Wav,
            Some("flac") => Format::Flac,
            _ => Format::Other,
        }
    }
}

/// What turns a sound file into sound.
pub trait Player {
    /// Whether it can play files of `format` (a decoder exists for it).
    fn supports(&self, format: Format) -> bool;
    /// Starts playing `path` and returns at once; an error is a sentence for the log.
    fn play(&self, path: &Path) -> Result<(), String>;
}

/// The shell's player: PipeWire playback needs a decoder, and the workspace has none, so it supports no format.
struct NoDecoder;

impl Player for NoDecoder {
    fn supports(&self, _format: Format) -> bool {
        false
    }

    fn play(&self, _path: &Path) -> Result<(), String> {
        Err("no decoder".to_owned())
    }
}

/// The bell: finds the sound and has the player play it.
pub struct Bell {
    player: Rc<dyn Player>,
    /// The directories sound themes are in (`$XDG_DATA_HOME/sounds`, `$XDG_DATA_DIRS/sounds`).
    theme_dirs: Vec<PathBuf>,
    theme: String,
    /// Why the bell is silent was logged.
    logged: Cell<bool>,
    /// The last theme lookup and when it was made (`LOOKUP_TTL`).
    lookup: RefCell<Option<(Instant, Found)>>,
}

/// Where the XDG data directories are: `$XDG_DATA_HOME` (else `~/.local/share`), then `$XDG_DATA_DIRS` (else
/// `/usr/local/share:/usr/share`), each with `sounds` below it.
fn system_theme_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".local/share"))
        });
    dirs.extend(home);
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    dirs.extend(
        data_dirs
            .split(':')
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from),
    );
    dirs.into_iter().map(|dir| dir.join("sounds")).collect()
}

impl Bell {
    /// The shell's bell: the system's sound themes and the shell's player.
    pub fn system() -> Bell {
        Bell::with(Rc::new(NoDecoder), system_theme_dirs(), DEFAULT_THEME)
    }

    /// A bell with a player, theme directories and a theme name.
    pub fn with(player: Rc<dyn Player>, theme_dirs: Vec<PathBuf>, theme: &str) -> Bell {
        Bell {
            player,
            theme_dirs,
            theme: theme.to_owned(),
            logged: Cell::new(false),
            lookup: RefCell::new(None),
        }
    }

    /// Plays the bell: a file, or the sound theme's bell. Silent (and logged once) when no file or no decoder exists.
    pub fn play(&self, sound: &BellSound) {
        match sound {
            BellSound::File(path) => {
                if self.player.supports(Format::of(path)) {
                    self.start(path);
                } else {
                    self.silent(&format!("no decoder for {:?} files", Format::of(path)));
                }
            }
            _ if !THEME_FORMATS
                .iter()
                .any(|format| self.player.supports(*format)) =>
            {
                // No file of the theme can be played: nothing on disk is looked at.
                self.silent("no decoder for any sound theme format");
            }
            _ => match self.theme_bell() {
                Found::File(path) => self.start(&path),
                Found::NoDecoder(formats) => {
                    self.silent(&format!(
                        "no decoder for the sound theme's {formats:?} bell"
                    ));
                }
                Found::Disabled | Found::Missing => {}
            },
        }
    }

    /// Hands a file to the player, which does not block.
    fn start(&self, path: &Path) {
        if let Err(error) = self.player.play(path) {
            log::debug!("bell: {}: {error}", path.display());
        }
    }

    /// The bell stays silent: logged once at info.
    fn silent(&self, reason: &str) {
        if !self.logged.replace(true) {
            log::info!("bell: {reason}; the bell stays silent");
        }
    }

    /// Whether the bell said why it is silent.
    #[cfg(test)]
    fn said_why_silent(&self) -> bool {
        self.logged.get()
    }

    /// [`Bell::find_theme_bell`], kept for `LOOKUP_TTL`: the lookup reads the disk, and a terminal may ring in a loop.
    fn theme_bell(&self) -> Found {
        if let Some((at, found)) = self.lookup.borrow().as_ref()
            && at.elapsed() < LOOKUP_TTL
        {
            return found.clone();
        }
        let found = self.find_theme_bell();
        *self.lookup.borrow_mut() = Some((Instant::now(), found.clone()));
        found
    }

    /// The sound theme's bell: the first file of the preferred event in the theme and the themes it inherits, in a
    /// format the player supports.
    fn find_theme_bell(&self) -> Found {
        let mut unsupported: Vec<Format> = Vec::new();
        for event in BELL_EVENTS {
            for name in shortened(event) {
                for theme in self.theme_chain() {
                    for file in self.theme_files(&theme, &name) {
                        if file.extension() == Some(OsStr::new("disabled")) {
                            // The theme turns this sound off: no bell at all.
                            return Found::Disabled;
                        }
                        let format = Format::of(&file);
                        if self.player.supports(format) {
                            return Found::File(file);
                        }
                        if !unsupported.contains(&format) {
                            unsupported.push(format);
                        }
                    }
                }
            }
        }
        if unsupported.is_empty() {
            Found::Missing
        } else {
            Found::NoDecoder(unsupported)
        }
    }

    /// The theme and the themes it inherits, in order, ending with the default theme.
    fn theme_chain(&self) -> Vec<String> {
        let mut chain: Vec<String> = Vec::new();
        let mut pending = vec![self.theme.clone()];
        while let Some(theme) = pending.pop() {
            if chain.contains(&theme) {
                continue;
            }
            // The first listed parent is tried first, so it is pushed last.
            pending.extend(self.inherits(&theme).into_iter().rev());
            chain.push(theme);
        }
        if !chain.iter().any(|theme| theme == DEFAULT_THEME) {
            chain.push(DEFAULT_THEME.to_owned());
        }
        chain
    }

    /// The `Inherits` list of a theme's `index.theme` (the first theme directory that has one).
    fn inherits(&self, theme: &str) -> Vec<String> {
        for dir in &self.theme_dirs {
            let Ok(text) = std::fs::read_to_string(dir.join(theme).join("index.theme")) else {
                continue;
            };
            return index_value(&text, "Sound Theme", "Inherits")
                .map(|value| {
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
        }
        Vec::new()
    }

    /// The files of the sound `name` in `theme`, in the order the specification prefers: by directory (the theme's
    /// `Directories`, `stereo` first), then by extension.
    fn theme_files(&self, theme: &str, name: &str) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for base in &self.theme_dirs {
            let root = base.join(theme);
            if !root.is_dir() {
                continue;
            }
            let listed = std::fs::read_to_string(root.join("index.theme"))
                .ok()
                .and_then(|text| index_value(&text, "Sound Theme", "Directories"))
                .map(|value| {
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|dir| !dir.is_empty())
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_else(|| vec!["stereo".to_owned()]);
            let mut directories = listed;
            // The stereo profile is the one the shell plays.
            directories.sort_by_key(|dir| dir != "stereo");
            for dir in directories {
                for extension in EXTENSIONS {
                    let file = root.join(&dir).join(format!("{name}.{extension}"));
                    if file.is_file() {
                        files.push(file);
                    }
                }
            }
        }
        files
    }
}

/// What the theme has for the bell.
#[derive(Clone)]
enum Found {
    /// A file in a format the player supports.
    File(PathBuf),
    /// Files only in formats no decoder exists for.
    NoDecoder(Vec<Format>),
    /// The theme turns the bell off.
    Disabled,
    /// The theme has no bell.
    Missing,
}

/// An event name and the shorter names the specification falls back to: the name with its last dash-separated part
/// dropped, until one part is left (`bell-window-system`, `bell-window`, `bell`).
fn shortened(event: &str) -> Vec<String> {
    let mut names = vec![event.to_owned()];
    let mut name = event;
    while let Some((shorter, _)) = name.rsplit_once('-') {
        names.push(shorter.to_owned());
        name = shorter;
    }
    names
}

/// `key` of `section` in an `index.theme` text.
fn index_value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(header) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            inside = header == section;
        } else if inside
            && let Some((name, value)) = line.split_once('=')
            && name.trim() == key
        {
            return Some(value.trim().to_owned());
        }
    }
    None
}

thread_local! {
    /// The shell's bell, made on the first sound.
    static BELL: RefCell<Option<Rc<Bell>>> = const { RefCell::new(None) };
}

/// Plays `Event::BellSound` through the shell's bell (docs/SHELL-P7.md section 7.7).
pub fn play(sound: &BellSound) {
    let bell = BELL.with(|cell| {
        cell.borrow_mut()
            .get_or_insert_with(|| Rc::new(Bell::system()))
            .clone()
    });
    bell.play(sound);
}

/// Follows `compositor` for `Event::BellSound` and plays each one through the shell's bell, for as long as the
/// returned subscription lives (docs/SHELL-P7.md section 7.7). The embedded input-method adapter holds it, so the
/// event table in `embedded/events.rs` must not handle the event too.
pub fn follow(compositor: &Compositor) -> Subscription {
    compositor.subscribe(move |change| {
        if let Change::Event(Event::BellSound(sound)) = change {
            play(sound);
        }
    })
}

/// [`follow`] with a bell of its own (the tests').
#[cfg(test)]
fn follow_with(compositor: &Compositor, bell: Rc<Bell>) -> Subscription {
    compositor.subscribe(move |change| {
        if let Change::Event(Event::BellSound(sound)) = change {
            bell.play(sound);
        }
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::core::settings::testing::TestDir;

    /// A player that supports some formats and records what it was asked to play.
    struct Recording {
        formats: Vec<Format>,
        played: RefCell<Vec<PathBuf>>,
    }

    impl Recording {
        fn new(formats: &[Format]) -> Rc<Recording> {
            Rc::new(Recording {
                formats: formats.to_vec(),
                played: RefCell::new(Vec::new()),
            })
        }
    }

    impl Player for Recording {
        fn supports(&self, format: Format) -> bool {
            self.formats.contains(&format)
        }

        fn play(&self, path: &Path) -> Result<(), String> {
            self.played.borrow_mut().push(path.to_owned());
            Ok(())
        }
    }

    /// A `sounds` directory in a test directory of its own.
    fn sounds(test: &str) -> (TestDir, PathBuf) {
        let dir = TestDir::new(&format!("bell-{test}"));
        let sounds = dir.path().join("sounds");
        fs::create_dir_all(&sounds).unwrap();
        (dir, sounds)
    }

    fn touch(dir: &Path, file: &str) {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"sound").unwrap();
    }

    #[test]
    fn a_format_is_what_the_extension_says_in_any_case() {
        assert_eq!(Format::of(Path::new("/a/bell.oga")), Format::Vorbis);
        assert_eq!(Format::of(Path::new("bell.OGG")), Format::Vorbis);
        assert_eq!(Format::of(Path::new("bell.wav")), Format::Wav);
        assert_eq!(Format::of(Path::new("bell.flac")), Format::Flac);
        assert_eq!(Format::of(Path::new("bell.mp3")), Format::Other);
        assert_eq!(Format::of(Path::new("bell")), Format::Other);
    }

    #[test]
    fn a_name_falls_back_at_its_dashes() {
        assert_eq!(
            shortened("bell-window-system"),
            ["bell-window-system", "bell-window", "bell"]
        );
        assert_eq!(shortened("bell"), ["bell"]);
    }

    #[test]
    fn the_default_bell_takes_the_first_format_a_decoder_exists_for() {
        let (_dir, sounds) = sounds("selection");
        touch(&sounds, "freedesktop/stereo/bell-window-system.oga");
        touch(&sounds, "freedesktop/stereo/bell-window-system.wav");

        // A decoder for both: the specification's order, Vorbis first.
        let player = Recording::new(&[Format::Vorbis, Format::Wav]);
        Bell::with(player.clone(), vec![sounds.clone()], "freedesktop").play(&BellSound::Default);
        assert_eq!(
            *player.played.borrow(),
            vec![sounds.join("freedesktop/stereo/bell-window-system.oga")]
        );

        // A decoder only for WAV: the WAV file.
        let player = Recording::new(&[Format::Wav]);
        let bell = Bell::with(player.clone(), vec![sounds.clone()], "freedesktop");
        bell.play(&BellSound::Default);
        assert_eq!(
            *player.played.borrow(),
            vec![sounds.join("freedesktop/stereo/bell-window-system.wav")]
        );
        assert!(!bell.said_why_silent());
    }

    #[test]
    fn without_a_decoder_for_the_themes_format_the_bell_logs_once_and_stays_silent() {
        let (_dir, sounds) = sounds("silent");
        touch(&sounds, "freedesktop/stereo/bell-window-system.oga");
        let player = Recording::new(&[Format::Wav]);
        let bell = Bell::with(player.clone(), vec![sounds], "freedesktop");
        assert!(!bell.said_why_silent());
        bell.play(&BellSound::Default);
        bell.play(&BellSound::Default);
        assert!(player.played.borrow().is_empty(), "nothing is played");
        assert!(bell.said_why_silent());
    }

    #[test]
    fn the_shells_own_player_supports_no_format() {
        // No decoder is in the workspace: the shell's bell is silent until one lands.
        let (_dir, sounds) = sounds("no-decoder");
        touch(&sounds, "freedesktop/stereo/bell.oga");
        let bell = Bell::with(Rc::new(NoDecoder), vec![sounds], "freedesktop");
        bell.play(&BellSound::Default);
        assert!(bell.said_why_silent());
    }

    #[test]
    fn a_file_is_played_when_its_format_is_supported_and_not_otherwise() {
        let player = Recording::new(&[Format::Wav]);
        let bell = Bell::with(player.clone(), Vec::new(), "freedesktop");
        bell.play(&BellSound::File(PathBuf::from("/sounds/ding.wav")));
        assert_eq!(
            *player.played.borrow(),
            vec![PathBuf::from("/sounds/ding.wav")]
        );
        assert!(!bell.said_why_silent());
        bell.play(&BellSound::File(PathBuf::from("/sounds/ding.mp3")));
        assert_eq!(player.played.borrow().len(), 1);
        assert!(bell.said_why_silent());
    }

    #[test]
    fn the_theme_inherits_and_a_disabled_sound_is_silent() {
        let (_dir, sounds) = sounds("inherits");
        fs::create_dir_all(sounds.join("custom")).unwrap();
        fs::write(
            sounds.join("custom/index.theme"),
            "[Sound Theme]\nName=Custom\nInherits=parent\nDirectories=stereo\n",
        )
        .unwrap();
        touch(&sounds, "parent/stereo/bell.wav");
        let player = Recording::new(&[Format::Wav]);
        Bell::with(player.clone(), vec![sounds.clone()], "custom").play(&BellSound::Default);
        assert_eq!(
            *player.played.borrow(),
            vec![sounds.join("parent/stereo/bell.wav")]
        );

        // The theme itself turns the bell off: the parent's sound is not played.
        touch(&sounds, "custom/stereo/bell-window-system.disabled");
        let player = Recording::new(&[Format::Wav]);
        let bell = Bell::with(player.clone(), vec![sounds], "custom");
        bell.play(&BellSound::Default);
        assert!(player.played.borrow().is_empty());
        assert!(
            !bell.said_why_silent(),
            "a disabled sound is not a missing decoder"
        );
    }

    #[test]
    fn a_player_without_any_decoder_never_looks_at_the_theme() {
        let (_dir, sounds) = sounds("no-lookup");
        touch(&sounds, "freedesktop/stereo/bell.oga");
        let bell = Bell::with(Recording::new(&[]), vec![sounds], "freedesktop");
        bell.play(&BellSound::Default);
        bell.play(&BellSound::Default);
        assert!(bell.said_why_silent());
        assert!(
            bell.lookup.borrow().is_none(),
            "the theme directories were not scanned"
        );
    }

    #[test]
    fn the_theme_lookup_is_kept_between_bells() {
        let (_dir, sounds) = sounds("cached");
        touch(&sounds, "freedesktop/stereo/bell.wav");
        let player = Recording::new(&[Format::Wav]);
        let bell = Bell::with(player.clone(), vec![sounds.clone()], "freedesktop");
        bell.play(&BellSound::Default);
        // The file goes away: the next bell still plays the one found, with no scan of the disk.
        fs::remove_file(sounds.join("freedesktop/stereo/bell.wav")).unwrap();
        bell.play(&BellSound::Default);
        assert_eq!(player.played.borrow().len(), 2);
        // An old lookup is made again.
        let old = Instant::now()
            .checked_sub(LOOKUP_TTL + Duration::from_secs(1))
            .expect("the clock is past the TTL");
        if let Some((at, _)) = bell.lookup.borrow_mut().as_mut() {
            *at = old;
        }
        bell.play(&BellSound::Default);
        assert_eq!(player.played.borrow().len(), 2, "the theme has no bell now");
    }

    #[test]
    fn a_theme_without_a_bell_is_silent_without_a_word() {
        let (_dir, sounds) = sounds("missing");
        fs::create_dir_all(sounds.join("freedesktop/stereo")).unwrap();
        let player = Recording::new(&[Format::Vorbis]);
        let bell = Bell::with(player.clone(), vec![sounds], "freedesktop");
        bell.play(&BellSound::Default);
        assert!(player.played.borrow().is_empty());
        assert!(!bell.said_why_silent());
    }

    #[test]
    fn the_compositors_bell_sound_event_rings_the_bell_and_nothing_else_does() {
        let (_host, compositor) =
            crate::services::input_method::testing::compositor(Default::default());
        let player = Recording::new(&[Format::Wav]);
        let bell = Rc::new(Bell::with(player.clone(), Vec::new(), "freedesktop"));
        let subscription = follow_with(&compositor, bell);

        compositor.handle_event(&Event::TextInputChanged(None));
        assert!(player.played.borrow().is_empty());
        compositor.handle_event(&Event::BellSound(BellSound::File(PathBuf::from(
            "/a/ding.wav",
        ))));
        assert_eq!(*player.played.borrow(), vec![PathBuf::from("/a/ding.wav")]);

        // Dropping the subscription ends it.
        drop(subscription);
        compositor.handle_event(&Event::BellSound(BellSound::File(PathBuf::from(
            "/a/ding.wav",
        ))));
        assert_eq!(player.played.borrow().len(), 1);
    }
}
