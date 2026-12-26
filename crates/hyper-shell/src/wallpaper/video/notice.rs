// Ported from mpvbackground 0.0.1 (MIT):
//   crates/daemon/src/notice.rs
// See LICENSES/MIT-mpvbackground.txt.
//
// PORT: the notice is drawn with HyperTK's `Text` items on a black `Rectangle` instead of an ASS event on mpv's OSD:
// the ASS canvas (720 units high, as wide as the screen's aspect) becomes the item's height divided by `PLAY_RES_Y`,
// so the title is 34 and the details 22 canvas units high, centred at the same nine places; ASS escaping is not needed
// (Text shows text as it is). "No video selected" names the settings app instead of mpvbackground.
//
// Owner: p5-wallpaper-video.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use hypertk::core::geom::Color;
use hypertk::elements::HAlign;
use hypertk::{Item, Memo, Prop, Rectangle, Text, Timer};

use super::playback::Role;
use crate::context::Shell;
use crate::widgets::icon;

/// How often a shown notice moves.
pub const SHIFT_INTERVAL: Duration = Duration::from_secs(60);
/// The canvas height the sizes and places are given in.
pub const PLAY_RES_Y: u32 = 720;
/// The title's size, canvas units.
pub const TITLE_SIZE: f64 = 34.0;
/// The details' size, canvas units.
pub const DETAIL_SIZE: f64 = 22.0;
/// Longest path shown in full, characters.
pub const MAX_PATH_CHARS: usize = 64;
/// Where the notice's centre goes, as fractions of the width and height.
pub const POSITIONS: [(f64, f64); 9] = [
    (0.50, 0.50),
    (0.42, 0.38),
    (0.58, 0.62),
    (0.40, 0.60),
    (0.60, 0.40),
    (0.45, 0.66),
    (0.55, 0.34),
    (0.38, 0.50),
    (0.62, 0.50),
];
/// The title's colour (`B0B0B0`), dim for OLED panels.
pub const TITLE_COLOR: Color = Color::new(176.0 / 255.0, 176.0 / 255.0, 176.0 / 255.0, 1.0);
/// The details' colour (`787878`).
pub const DETAIL_COLOR: Color = Color::new(120.0 / 255.0, 120.0 / 255.0, 120.0 / 255.0, 1.0);

/// Why there is no video to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    NoVideo(Role),
    NotFound(PathBuf),
    Unsupported { path: PathBuf, reason: String },
}

impl Notice {
    /// "No video selected", "Video file not found", "Video format not supported".
    pub fn title(&self) -> &'static str {
        match self {
            Notice::NoVideo(_) => "No video selected",
            Notice::NotFound(_) => "Video file not found",
            Notice::Unsupported { .. } => "Video format not supported",
        }
    }

    /// The lines under the title: "Choose a video in the screensaver settings." (or wallpaper); the short path; the
    /// short path and the reason.
    pub fn details(&self) -> Vec<String> {
        match self {
            Notice::NoVideo(role) => {
                vec![format!("Choose a video in the {} settings.", role.label())]
            }
            Notice::NotFound(path) => vec![short_path(path)],
            Notice::Unsupported { path, reason } => vec![short_path(path), reason.clone()],
        }
    }

    /// One line for the log and `status`: `Video file not found (/videos/a.mp4)`.
    pub fn describe(&self) -> String {
        match self {
            Notice::NoVideo(_) => self.title().to_owned(),
            Notice::NotFound(path) => format!("{} ({})", self.title(), path.display()),
            Notice::Unsupported { path, reason } => {
                format!("{} ({}: {reason})", self.title(), path.display())
            }
        }
    }
}

/// The centre of the notice at `step`, as fractions (the walk starts over after nine).
pub fn position(step: u32) -> (f64, f64) {
    POSITIONS[step as usize % POSITIONS.len()]
}

/// A path that fits one line: a long one keeps its start and its end (the file name) with "…" between
/// (`MAX_PATH_CHARS` characters in all).
pub fn short_path(path: &Path) -> String {
    let text = path.display().to_string();
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= MAX_PATH_CHARS {
        return text;
    }
    let tail = MAX_PATH_CHARS * 2 / 3;
    let head = MAX_PATH_CHARS - tail - 1;
    let start: String = chars[..head].iter().collect();
    let end: String = chars[chars.len() - tail..].iter().collect();
    format!("{start}…{end}")
}

/// A notice on black, filling its parent; it moves to the next place every [`SHIFT_INTERVAL`] while visible.
pub struct NoticeView {
    pub item: Item,
    /// What it says; `None` shows black only.
    pub notice: Prop<Option<Notice>>,
    /// The place (index into [`POSITIONS`]).
    #[allow(dead_code, reason = "bound inside; read by the tests")]
    pub step: Prop<u32>,
    /// The black under the text.
    #[allow(
        dead_code,
        reason = "the elements live with the view; the tests read them"
    )]
    background: Rectangle,
    /// The title and the details, centred at the place.
    #[allow(
        dead_code,
        reason = "the elements live with the view; the tests read them"
    )]
    block: Item,
    #[allow(
        dead_code,
        reason = "the elements live with the view; the tests read them"
    )]
    title: Text,
    #[allow(
        dead_code,
        reason = "the elements live with the view; the tests read them"
    )]
    details: Text,
    /// Moves the notice while it is shown.
    #[allow(
        dead_code,
        reason = "runs while it lives; the tests shorten its interval"
    )]
    shift: Timer,
}

impl NoticeView {
    /// Title and details in the shell's sans-serif font (`Fonts`), centred lines.
    pub fn new(shell: &Shell) -> Rc<NoticeView> {
        let item = Item::new();
        item.set_debug_name("VideoNotice");
        let notice: Prop<Option<Notice>> = Prop::new(None);
        let step = Prop::new(0u32);

        let background = Rectangle::new();
        item.add_child(&background);
        background.anchors().fill(Some(&item));
        background.color.set(Color::BLACK);

        let block = Item::new();
        block.set_debug_name("VideoNotice.block");
        item.add_child(&block);

        // ASS's `\fs34` and `\fs22` on a canvas `PLAY_RES_Y` high: fractions of the item's height.
        let title = icon::text(shell);
        block.add_child(&title);
        title.color.set(TITLE_COLOR);
        title.horizontal_alignment.set(HAlign::Center);
        {
            let notice = notice.clone();
            title.text.bind(move || {
                notice.with(|notice| {
                    notice
                        .as_ref()
                        .map(|n| n.title().to_owned())
                        .unwrap_or_default()
                })
            });
        }
        {
            let item = item.clone();
            title.font_size.bind(move || {
                (f64::from(item.height.get()) * TITLE_SIZE / f64::from(PLAY_RES_Y)) as f32
            });
        }
        let details = icon::text(shell);
        block.add_child(&details);
        details.color.set(DETAIL_COLOR);
        details.horizontal_alignment.set(HAlign::Center);
        {
            let notice = notice.clone();
            details.text.bind(move || {
                notice.with(|notice| {
                    notice
                        .as_ref()
                        .map(|n| n.details().join("\n"))
                        .unwrap_or_default()
                })
            });
        }
        {
            let item = item.clone();
            details.font_size.bind(move || {
                (f64::from(item.height.get()) * DETAIL_SIZE / f64::from(PLAY_RES_Y)) as f32
            });
        }

        // The block: as wide as its widest line, the lines centred in it (ASS `\an5`), the details under the title.
        {
            let (title, details) = (title.clone(), details.clone());
            block
                .width
                .bind(move || title.implicit_width.get().max(details.implicit_width.get()));
        }
        {
            let (title, details) = (title.clone(), details.clone());
            block
                .height
                .bind(move || title.implicit_height.get() + details.implicit_height.get());
        }
        {
            let block = block.clone();
            title.width.bind(move || block.width.get());
        }
        {
            let block = block.clone();
            details.width.bind(move || block.width.get());
        }
        {
            let title = title.clone();
            details.y.bind(move || title.implicit_height.get());
        }
        {
            let (item, placed, step) = (item.clone(), block.clone(), step.clone());
            block.x.bind(move || {
                let (fx, _) = position(step.get());
                (fx * f64::from(item.width.get()) - f64::from(placed.width.get()) / 2.0) as f32
            });
        }
        {
            let (item, placed, step) = (item.clone(), block.clone(), step.clone());
            block.y.bind(move || {
                let (_, fy) = position(step.get());
                (fy * f64::from(item.height.get()) - f64::from(placed.height.get()) / 2.0) as f32
            });
        }
        {
            let notice = notice.clone();
            block.visible.bind(move || notice.with(Option::is_some));
        }

        // The walk: one place further every SHIFT_INTERVAL while a notice is shown.
        let shift = Timer::with_interval(SHIFT_INTERVAL);
        shift.repeat.set(true);
        {
            let (item, notice) = (item.clone(), notice.clone());
            let shown = Memo::new(move || notice.with(Option::is_some) && item.effective_visible());
            shift.running.bind(move || shown.get());
        }
        {
            let step = step.clone();
            let subscription = shift
                .triggered
                .connect(move |()| step.set(step.get_untracked().wrapping_add(1)));
            item.scope().add(subscription);
        }

        Rc::new(NoticeView {
            item,
            notice,
            step,
            background,
            block,
            title,
            details,
            shift,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use hypertk::core::EventLoop;
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    #[test]
    fn titles_and_details() {
        assert_eq!(
            Notice::NoVideo(Role::Screensaver).title(),
            "No video selected"
        );
        assert_eq!(
            Notice::NoVideo(Role::Screensaver).details(),
            ["Choose a video in the screensaver settings."]
        );
        assert_eq!(
            Notice::NoVideo(Role::Wallpaper).details(),
            ["Choose a video in the wallpaper settings."]
        );
        assert_eq!(
            Notice::NoVideo(Role::Wallpaper).describe(),
            "No video selected"
        );
        let missing = Notice::NotFound("/videos/a.mp4".into());
        assert_eq!(missing.title(), "Video file not found");
        assert_eq!(missing.details(), ["/videos/a.mp4"]);
        assert_eq!(missing.describe(), "Video file not found (/videos/a.mp4)");
        let unsupported = Notice::Unsupported {
            path: "/videos/a.mkv".into(),
            reason: "the graphics hardware cannot decode AV1".into(),
        };
        assert_eq!(unsupported.title(), "Video format not supported");
        assert_eq!(
            unsupported.details(),
            ["/videos/a.mkv", "the graphics hardware cannot decode AV1"]
        );
        assert_eq!(
            unsupported.describe(),
            "Video format not supported (/videos/a.mkv: the graphics hardware cannot decode AV1)"
        );
    }

    #[test]
    fn notice_moves_and_stays_near_the_middle() {
        // mpvbackground's bounds on a 1280 × 720 canvas: x 480..=800, y 240..=480.
        let places: Vec<(f64, f64)> = (0..POSITIONS.len() as u32).map(position).collect();
        for (index, place) in places.iter().enumerate() {
            assert!(
                !places[index + 1..].contains(place),
                "position {index} repeats within one round"
            );
            assert!(
                (0.375..=0.625).contains(&place.0) && (1.0 / 3.0..=2.0 / 3.0).contains(&place.1),
                "{place:?}"
            );
        }
        assert_eq!(
            position(POSITIONS.len() as u32),
            places[0],
            "the walk starts over"
        );
        assert_eq!(
            position(u32::MAX),
            places[u32::MAX as usize % POSITIONS.len()]
        );
        assert_eq!(SHIFT_INTERVAL, Duration::from_secs(60));
    }

    #[test]
    fn long_paths_keep_start_and_file_name() {
        let long = PathBuf::from(format!(
            "/srv/videos/{}/the-video-file-name.mkv",
            "deeply/nested/".repeat(8)
        ));
        let short = short_path(&long);
        assert_eq!(short.chars().count(), MAX_PATH_CHARS);
        assert!(short.starts_with("/srv/videos/"), "{short}");
        assert!(short.ends_with("/the-video-file-name.mkv"), "{short}");
        assert!(short.contains('…'), "{short}");
        assert_eq!(short_path(Path::new("/v/a.mp4")), "/v/a.mp4");
        let exactly: String = "/".to_owned() + &"a".repeat(MAX_PATH_CHARS - 1);
        assert_eq!(
            short_path(Path::new(&exactly)),
            exactly,
            "64 characters stay whole"
        );
    }

    fn event_loop() -> EventLoop {
        EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
    }

    /// A notice view filling a headless window of `size`.
    fn shown(size: Size) -> (EventLoop, HeadlessWindow, Rc<NoticeView>) {
        let event_loop = event_loop();
        let shell = ShellContext::headless(HeadlessOptions::default());
        let window = HeadlessWindow::new(size);
        let view = NoticeView::new(&shell);
        window.content_item().add_child(&view.item);
        view.item.anchors().fill(Some(&window.content_item()));
        window.frame(Duration::from_millis(16));
        (event_loop, window, view)
    }

    /// The centre of the title and details block.
    fn centre(view: &NoticeView) -> (f64, f64) {
        (
            f64::from(view.block.x.get()) + f64::from(view.block.width.get()) / 2.0,
            f64::from(view.block.y.get()) + f64::from(view.block.height.get()) / 2.0,
        )
    }

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5
    }

    #[test]
    fn the_notice_view_draws_the_title_and_details_on_black() {
        let (_loop, _window, view) = shown(Size::new(1280.0, 720.0));
        assert_eq!(view.background.color.get(), Color::BLACK);
        assert!(!view.block.visible.get(), "black only without a notice");
        assert_eq!(view.title.text.get(), "");
        view.notice.set(Some(Notice::Unsupported {
            path: "/videos/a.mkv".into(),
            reason: "the graphics hardware cannot decode AV1".into(),
        }));
        assert!(view.block.visible.get());
        assert_eq!(view.title.text.get(), "Video format not supported");
        assert_eq!(
            view.details.text.get(),
            "/videos/a.mkv\nthe graphics hardware cannot decode AV1"
        );
        assert_eq!(view.title.color.get(), TITLE_COLOR);
        assert_eq!(view.details.color.get(), DETAIL_COLOR);
        assert_eq!(
            TITLE_COLOR,
            Color::new(176.0 / 255.0, 176.0 / 255.0, 176.0 / 255.0, 1.0)
        );
        assert_eq!(
            DETAIL_COLOR,
            Color::new(120.0 / 255.0, 120.0 / 255.0, 120.0 / 255.0, 1.0)
        );
        // ASS `\fs34` and `\fs22` on the 720-unit canvas.
        assert_eq!(view.title.font_size.get(), 34.0);
        assert_eq!(view.details.font_size.get(), 22.0);
        assert_eq!(view.title.horizontal_alignment.get(), HAlign::Center);
        assert_eq!(view.details.horizontal_alignment.get(), HAlign::Center);
        // The block's centre at the first place.
        assert!(close(centre(&view), (640.0, 360.0)), "{:?}", centre(&view));
        assert!(
            view.details.y.get() >= view.title.y.get(),
            "the details under the title"
        );
    }

    #[test]
    fn the_notice_scales_with_the_screen_height() {
        let (_loop, _window, view) = shown(Size::new(2560.0, 1440.0));
        view.notice
            .set(Some(Notice::NotFound("/videos/a.mp4".into())));
        assert_eq!(view.title.font_size.get(), 68.0);
        assert_eq!(view.details.font_size.get(), 44.0);
        assert!(close(centre(&view), (1280.0, 720.0)), "{:?}", centre(&view));
    }

    #[test]
    fn the_notice_moves_on_every_shift() {
        let (event_loop, window, view) = shown(Size::new(1280.0, 720.0));
        assert!(!view.shift.running.get(), "no walk without a notice");
        view.notice.set(Some(Notice::NoVideo(Role::Wallpaper)));
        assert!(view.shift.running.get());
        assert_eq!(view.shift.interval.get(), SHIFT_INTERVAL);
        // A short interval for the test, through the timer.
        view.shift.interval.set(Duration::from_millis(30));
        let deadline = Instant::now() + Duration::from_secs(3);
        while view.step.get() < 1 && Instant::now() < deadline {
            event_loop
                .dispatch(Some(Duration::from_millis(5)))
                .expect("the loop");
        }
        assert!(view.step.get() >= 1);
        view.step.set(1);
        window.frame(Duration::from_millis(32));
        let expected = (POSITIONS[1].0 * 1280.0, POSITIONS[1].1 * 720.0);
        assert!(
            close(centre(&view), expected),
            "{:?} vs {expected:?}",
            centre(&view)
        );
        // Hidden, it does not walk.
        view.item.visible.set(false);
        assert!(!view.shift.running.get());
    }
}
