// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/MediaCard.qml
// See LICENSES/Apache-2.0.txt.
//
// The media player in quick settings, like Android's media card (SystemUI media/controls, qs_media_* in
// res/values/dimens.xml: 16 dp padding, a 72 dp wide play button): the album art behind a dark scrim, the track and
// the artist, play and pause, the previous and next tracks and the progress, which a click moves when the player can
// seek. A click on the title raises the player. The art is clipped to the card's rounded corners.
//
// PORT: the player is a `MediaPlayer` snapshot; its methods are the `Mpris` adapter's (by id); the position timer calls
// `Mpris::update_position` (the QML's `positionChanged()`). The art's URL is read as a file (`file://` URLs and
// absolute paths); the toolkit loads no remote images, so an `http(s)` art URL shows no art (the card then draws as
// without art, as the QML does while its Image is not Ready). The app's icon is the theme icon of the desktop entry,
// hidden while it is not found (`Quickshell.iconPath(name, true)` giving ""). The anchors of the progress track that
// follow `elapsed.visible`/`total.visible` are bindings of its x and width. The inline `MediaButton` component is a
// private struct.
//
// Owner: p2-shade.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use hypertk::a11y::Role;
use hypertk::core::geom::{Color, Point, Size};
use hypertk::focus::is_press;
use hypertk::image::ImageSource;
use hypertk::input::{CursorShape, Keysym};
use hypertk::scene::{FillMode, GradientStop};
use hypertk::text::{Elide, Feature, Tag};
use hypertk::{
    ClippingRectangle, Column, Gradient, HoverHandler, Image, ImageStatus, Item, Memo, Prop,
    Rectangle, Row, Signal, TapHandler, Text, Timer,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::services::desktop_entries::AppEntry;
use crate::services::mpris::MediaPlayer;
use crate::widgets::icon::{self, Icon};

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// The media player in quick settings: art, title, artist, the app, previous/play/next, a seek bar.
#[allow(
    dead_code,
    reason = "members of MediaCard.qml's interface, read by quick settings and the tests"
)]
pub struct MediaCard {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `player`.
    pub player: Prop<Option<MediaPlayer>>,
    /// `hasArt`.
    pub has_art: Memo<bool>,
    /// `contentColor`.
    pub content_color: Memo<Color>,
    /// `entry`: the player's desktop entry.
    pub entry: Memo<Option<AppEntry>>,
    parts: CardParts,
}

/// The card's children, timer and handlers.
#[allow(dead_code, reason = "the children are kept with the card")]
struct CardParts {
    card: ClippingRectangle,
    art: Image,
    scrim: Rectangle,
    position_timer: Timer,
    title_column: Column,
    app_row: Row,
    app_icon: Image,
    app_name: Text,
    title: Text,
    artist: Text,
    title_tap: TapHandler,
    play_button: Rectangle,
    play_layer: Rectangle,
    play_ring: Rectangle,
    play_icon: Rc<Icon>,
    play_hover: HoverHandler,
    play_tap: TapHandler,
    controls: Row,
    previous: Rc<MediaButton>,
    progress: Item,
    elapsed: Text,
    track: Rectangle,
    track_fill: Rectangle,
    total: Text,
    seek_tap: TapHandler,
    next: Rc<MediaButton>,
    /// How often the position timer asked for the position (the tests count it).
    position_updates: Rc<Cell<u32>>,
}

impl MediaCard {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<MediaCard> {
        let theme = shell.theme.clone();
        let mpris = shell.services.mpris.clone();
        let card = ClippingRectangle::new();
        let item = card.item.clone();
        let player: Prop<Option<MediaPlayer>> = Prop::new(None);
        let padding = cloned!(profile => Memo::new(move || profile.dp(16.0)));
        let touch = profile.touch_first.clone();
        let button_size = cloned!(profile, touch => Memo::new(move || {
            profile.dp(if touch.get() { 48.0 } else { 40.0 })
        }));
        // Looked up again when the desktop entries are (re)loaded.
        let entry = {
            let (entries, player) = (shell.services.desktop_entries.clone(), player.clone());
            Memo::new(move || {
                let _reloaded = entries.applications.with(Vec::len);
                player
                    .with(|player| {
                        player
                            .as_ref()
                            .filter(|player| !player.desktop_entry.is_empty())
                            .map(|player| player.desktop_entry.clone())
                    })
                    .and_then(|name| entries.heuristic_lookup(&name))
            })
        };
        cloned!(profile => card.radius.bind(move || profile.surface_radius(24.0) as f32));
        cloned!(theme => card.color.bind(move || theme.surface_container_high.get()));

        let art = Image::new();
        item.add_child(&art);
        art.anchors().fill(Some(&item));
        cloned!(player => art.source.bind(move || {
            player.with(|player| player.as_ref().and_then(|player| art_source(&player.track_art_url)))
        }));
        art.fill_mode.set(FillMode::PreserveAspectCrop);
        {
            let width = item.width.clone();
            art.source_size
                .bind(move || Some(Size::new(width.get(), 0.0)));
        }
        let has_art = {
            let (player, status) = (player.clone(), art.status.clone());
            Memo::new(move || {
                player.with(|player| {
                    player
                        .as_ref()
                        .is_some_and(|player| !player.track_art_url.is_empty())
                }) && status.get() == ImageStatus::Ready
            })
        };
        cloned!(has_art => art.visible.bind(move || has_art.get()));
        let content_color = cloned!(has_art, theme => Memo::new(move || {
            if has_art.get() { Color::WHITE } else { theme.surface_text.get() }
        }));

        // Keeps white text readable over any picture.
        let scrim = Rectangle::new();
        item.add_child(&scrim);
        scrim.anchors().fill(Some(&item));
        cloned!(has_art => scrim.visible.bind(move || has_art.get()));
        scrim.gradient.set(Some(Gradient::Horizontal(vec![
            GradientStop {
                offset: 0.0,
                color: Color::new(0.0, 0.0, 0.0, 0.72),
            },
            GradientStop {
                offset: 1.0,
                color: Color::new(0.0, 0.0, 0.0, 0.35),
            },
        ])));

        // The runtime does not move the position by itself.
        let position_timer = Timer::new();
        position_timer.interval.set(Duration::from_millis(1000));
        position_timer.repeat.set(true);
        {
            let (item, player) = (item.clone(), player.clone());
            position_timer
                .running
                .bind(move || item.effective_visible() && is_playing(&player));
        }
        let position_updates = Rc::new(Cell::new(0_u32));
        cloned!(mpris, player, position_updates => position_timer.triggered.connect(move |()| {
            if let Some(id) = player_id(&player) {
                position_updates.set(position_updates.get() + 1);
                mpris.update_position(&id);
            }
        }))
        .detach();

        // Play and pause: a 72 dp wide pill (qs_media_session_play_button_width).
        let play_button = Rectangle::new();
        item.add_child(&play_button);
        play_button.anchors().right(Some(item.right()));
        cloned!(padding => play_button.anchors().right_margin.bind(move || padding.get() as f32));
        cloned!(padding => play_button.y.bind(move || padding.get() as f32));
        cloned!(profile => play_button.width.bind(move || profile.dp(72.0) as f32));
        cloned!(button_size => play_button.height.bind(move || button_size.get() as f32));
        {
            let height = play_button.height.clone();
            play_button.radius.bind(move || height.get() / 2.0);
        }
        cloned!(theme => play_button.color.bind(move || theme.primary.get()));
        play_button.active_focus_on_tab().set(true);
        {
            let accessible = play_button.accessible();
            accessible.role.set(Role::Button);
            cloned!(player => accessible.name.bind(move || {
                if is_playing(&player) { "Pause".to_owned() } else { "Play".to_owned() }
            }));
        }
        cloned!(mpris, player => play_button.on_key(move |event| {
            if is_press(event) && (event.keysym == Keysym::SPACE || event.keysym == Keysym::RETURN) {
                if let Some(id) = player_id(&player) {
                    mpris.toggle_playing(&id);
                }
                return true;
            }
            false
        }))
        .detach();
        let play_layer = Rectangle::new();
        play_button.add_child(&play_layer);
        play_layer.anchors().fill(Some(&play_button));
        {
            let radius = play_button.radius.clone();
            play_layer.radius.bind(move || radius.get());
        }
        cloned!(theme => play_layer.color.bind(move || theme.primary_text.get()));
        let play_ring = Rectangle::new();
        play_button.add_child(&play_ring);
        play_ring.anchors().fill(Some(&play_button));
        cloned!(profile => play_ring.anchors().margins.bind(move || -profile.dp(3.0) as f32));
        {
            let height = play_ring.height.clone();
            play_ring.radius.bind(move || height.get() / 2.0);
        }
        play_ring.color.set(Color::TRANSPARENT);
        cloned!(profile => play_ring.border_width.bind(move || profile.dp(2.0) as f32));
        cloned!(theme => play_ring.border_color.bind(move || theme.secondary.get()));
        {
            let focus = play_button.active_focus();
            play_ring.visible.bind(move || focus.get());
        }
        let play_icon = Icon::new(shell);
        play_button.add_child(&play_icon.item);
        play_icon.item.anchors().center_in(Some(&play_button));
        cloned!(player => play_icon.name.bind(move || {
            if is_playing(&player) { "pause".to_owned() } else { "play_arrow".to_owned() }
        }));
        cloned!(profile => play_icon.size.bind(move || profile.dp(24.0)));
        cloned!(theme => play_icon.color.bind(move || theme.primary_text.get()));
        play_icon.filled.set(true);
        let play_hover = HoverHandler::new(&play_button);
        play_hover.cursor_shape.set(Some(CursorShape::Pointer));
        let play_tap = TapHandler::new(&play_button);
        cloned!(player => play_tap.enabled.bind(move || {
            player.with(|player| player.as_ref().is_some_and(|player| player.can_toggle_playing))
        }));
        cloned!(mpris, player => play_tap.tapped.connect(move |_| {
            if let Some(id) = player_id(&player) {
                mpris.toggle_playing(&id);
            }
        }))
        .detach();
        state_layer(&play_layer, &play_tap, &play_hover);

        let title_column = Column::new();
        item.add_child(&title_column);
        cloned!(padding => title_column.x.bind(move || padding.get() as f32));
        cloned!(padding => title_column.y.bind(move || padding.get() as f32));
        {
            let (play_x, x, profile) = (
                play_button.x.clone(),
                title_column.x.clone(),
                profile.clone(),
            );
            title_column
                .width
                .bind(move || play_x.get() - x.get() - profile.dp(12.0) as f32);
        }
        cloned!(profile => title_column.spacing.bind(move || profile.dp(2.0) as f32));

        let app_row = Row::new();
        title_column.add_child(&app_row);
        cloned!(profile => app_row.spacing.bind(move || profile.dp(6.0) as f32));
        let app_icon = Image::new();
        app_row.add_child(&app_icon);
        cloned!(profile => app_icon.width.bind(move || profile.dp(16.0) as f32));
        {
            let width = app_icon.width.clone();
            app_icon.height.bind(move || width.get());
        }
        app_icon
            .anchors()
            .vertical_center(Some(app_row.vertical_center()));
        cloned!(entry => app_icon.source.bind(move || {
            entry.with(|entry| {
                entry
                    .as_ref()
                    .filter(|entry| !entry.icon().is_empty())
                    .map(|entry| ImageSource::Icon(entry.icon().to_owned()))
            })
        }));
        {
            let (width, height) = (app_icon.width.clone(), app_icon.height.clone());
            app_icon
                .source_size
                .bind(move || Some(Size::new(width.get() * 2.0, height.get() * 2.0)));
        }
        {
            let (source, status) = (app_icon.source.clone(), app_icon.status.clone());
            app_icon
                .visible
                .bind(move || source.with(Option::is_some) && status.get() != ImageStatus::Error);
        }
        let app_name = icon::text(shell);
        app_row.add_child(&app_name);
        cloned!(entry, player => app_name.text.bind(move || {
            let name = entry.with(|entry| entry.as_ref().map(|entry| entry.name().to_owned()).unwrap_or_default());
            if !name.is_empty() {
                return name;
            }
            player.with(|player| player.as_ref().map(|player| player.identity.clone()).unwrap_or_default())
        }));
        cloned!(content_color => app_name.color.bind(move || content_color.get()));
        app_name.opacity.set(0.8);
        cloned!(profile => app_name.font_size.bind(move || icon::pixel_size(profile.dp(12.0))));

        let title = icon::text(shell);
        title_column.add_child(&title);
        {
            let width = title_column.width.clone();
            title.width.bind(move || width.get());
        }
        cloned!(player => title.text.bind(move || {
            let text = player.with(|player| player.as_ref().map(|player| player.track_title.clone()).unwrap_or_default());
            if text.is_empty() { "Unknown track".to_owned() } else { text }
        }));
        cloned!(content_color => title.color.bind(move || content_color.get()));
        title.elide.set(Elide::End);
        cloned!(profile => title.font_size.bind(move || icon::pixel_size(profile.dp(16.0))));
        title.font_weight.set(icon::MEDIUM);

        let artist = icon::text(shell);
        title_column.add_child(&artist);
        {
            let width = title_column.width.clone();
            artist.width.bind(move || width.get());
        }
        cloned!(player => artist.text.bind(move || {
            player.with(|player| player.as_ref().map(|player| player.track_artist.clone()).unwrap_or_default())
        }));
        {
            let text = artist.text.clone();
            artist.visible.bind(move || !text.with(String::is_empty));
        }
        cloned!(content_color => artist.color.bind(move || content_color.get()));
        artist.opacity.set(0.8);
        artist.elide.set(Elide::End);
        cloned!(profile => artist.font_size.bind(move || icon::pixel_size(profile.dp(14.0))));

        let title_tap = TapHandler::new(&title_column);
        cloned!(player => title_tap.enabled.bind(move || {
            player.with(|player| player.as_ref().is_some_and(|player| player.can_raise))
        }));
        {
            let (mpris, player, state) = (mpris.clone(), player.clone(), shell.shell_state.clone());
            title_tap
                .tapped
                .connect(move |_| {
                    if let Some(id) = player_id(&player) {
                        mpris.raise(&id);
                    }
                    state.close_all();
                })
                .detach();
        }

        let controls = Row::new();
        item.add_child(&controls);
        cloned!(padding, profile => controls.x.bind(move || (padding.get() - profile.dp(8.0)) as f32));
        {
            let (width, x) = (item.width.clone(), controls.x.clone());
            controls.width.bind(move || width.get() - 2.0 * x.get());
        }
        controls.anchors().bottom(Some(item.bottom()));
        cloned!(padding => controls.anchors().bottom_margin.bind(move || padding.get() as f32));
        cloned!(button_size => controls.height.bind(move || button_size.get() as f32));

        let previous = MediaButton::new(shell, &profile, &button_size, &content_color, &theme);
        previous.icon.set("skip_previous".to_owned());
        controls.add_child(&previous.item);
        cloned!(player => previous.item.enabled.bind(move || {
            player.with(|player| player.as_ref().is_some_and(|player| player.can_go_previous))
        }));
        cloned!(mpris, player => previous.clicked.connect(move |()| {
            if let Some(id) = player_id(&player) {
                mpris.previous(&id);
            }
        }))
        .detach();

        // The progress; a click moves it when the player can seek.
        let progress = Item::new();
        controls.add_child(&progress);
        {
            let (width, button_size) = (controls.width.clone(), button_size.clone());
            progress
                .width
                .bind(move || width.get() - 2.0 * button_size.get() as f32);
        }
        {
            let height = controls.height.clone();
            progress.height.bind(move || height.get());
        }
        let fraction = cloned!(player => Memo::new(move || {
            player.with(|player| match player {
                Some(player) if player.length_supported && player.length > 0.0 => {
                    (player.position / player.length).min(1.0)
                }
                _ => 0.0,
            })
        }));
        let length_supported = cloned!(player => Memo::new(move || {
            player.with(|player| player.as_ref().is_some_and(|player| player.length_supported))
        }));
        let tabular = vec![Feature {
            tag: Tag::new(b"tnum"),
            value: 1,
        }];
        let elapsed = icon::text(shell);
        progress.add_child(&elapsed);
        elapsed
            .anchors()
            .vertical_center(Some(progress.vertical_center()));
        cloned!(profile => elapsed.x.bind(move || profile.dp(4.0) as f32));
        cloned!(length_supported => elapsed.visible.bind(move || length_supported.get()));
        cloned!(player => elapsed.text.bind(move || {
            hyper_shell_logic::shade::shade_layout::format_duration(
                player.with(|player| player.as_ref().map_or(0.0, |player| player.position)),
            )
        }));
        cloned!(content_color => elapsed.color.bind(move || content_color.get()));
        elapsed.opacity.set(0.8);
        cloned!(profile => elapsed.font_size.bind(move || icon::pixel_size(profile.dp(12.0))));
        elapsed.font_features.set(tabular.clone());

        let total = icon::text(shell);
        progress.add_child(&total);
        total
            .anchors()
            .vertical_center(Some(progress.vertical_center()));
        total.anchors().right(Some(progress.right()));
        cloned!(profile => total.anchors().right_margin.bind(move || profile.dp(4.0) as f32));
        cloned!(length_supported => total.visible.bind(move || length_supported.get()));
        cloned!(player => total.text.bind(move || {
            hyper_shell_logic::shade::shade_layout::format_duration(
                player.with(|player| player.as_ref().map_or(0.0, |player| player.length)),
            )
        }));
        cloned!(content_color => total.color.bind(move || content_color.get()));
        total.opacity.set(0.8);
        cloned!(profile => total.font_size.bind(move || icon::pixel_size(profile.dp(12.0))));
        total.font_features.set(tabular);

        let track = Rectangle::new();
        progress.add_child(&track);
        track
            .anchors()
            .vertical_center(Some(progress.vertical_center()));
        {
            let (shown, x, width, profile) = (
                elapsed.visible.clone(),
                elapsed.x.clone(),
                elapsed.width.clone(),
                profile.clone(),
            );
            track.x.bind(move || {
                let left = if shown.get() {
                    x.get() + width.get()
                } else {
                    0.0
                };
                left + profile.dp(8.0) as f32
            });
        }
        {
            let (shown, total_x, progress_width, track_x, profile) = (
                total.visible.clone(),
                total.x.clone(),
                progress.width.clone(),
                track.x.clone(),
                profile.clone(),
            );
            track.width.bind(move || {
                let right = if shown.get() {
                    total_x.get()
                } else {
                    progress_width.get()
                };
                (right - profile.dp(8.0) as f32 - track_x.get()).max(0.0)
            });
        }
        cloned!(profile => track.height.bind(move || profile.dp(4.0) as f32));
        {
            let (height, profile) = (track.height.clone(), profile.clone());
            track
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        cloned!(content_color => track.color.bind(move || Theme::with_alpha(content_color.get(), 0.3)));
        let track_fill = Rectangle::new();
        track.add_child(&track_fill);
        {
            let (width, fraction) = (track.width.clone(), fraction.clone());
            track_fill
                .width
                .bind(move || width.get() * fraction.get() as f32);
        }
        {
            let height = track.height.clone();
            track_fill.height.bind(move || height.get());
        }
        {
            let radius = track.radius.clone();
            track_fill.radius.bind(move || radius.get());
        }
        cloned!(has_art, theme => track_fill.color.bind(move || {
            if has_art.get() { Color::WHITE } else { theme.primary.get() }
        }));

        let seek_tap = TapHandler::new(&progress);
        cloned!(player => seek_tap.enabled.bind(move || {
            player.with(|player| player.as_ref().is_some_and(|player| player.can_seek && player.length_supported))
        }));
        {
            let (mpris, player, track, progress_item) = (
                mpris.clone(),
                player.clone(),
                track.clone(),
                progress.clone(),
            );
            seek_tap
                .tapped
                .connect(move |event| {
                    let Some((id, length)) = hypertk::untracked(|| {
                        player.with(|player| {
                            player
                                .as_ref()
                                .map(|player| (player.id.clone(), player.length))
                        })
                    }) else {
                        return;
                    };
                    let point = track
                        .map_from_item(Point::new(event.position.x, 0.0), Some(&progress_item));
                    let value = hyper_shell_logic::shade::shade_layout::slider_value(
                        f64::from(point.x),
                        f64::from(track.width.get_untracked()),
                    );
                    mpris.set_position(&id, value * length);
                })
                .detach();
        }

        let next = MediaButton::new(shell, &profile, &button_size, &content_color, &theme);
        next.icon.set("skip_next".to_owned());
        controls.add_child(&next.item);
        cloned!(player => next.item.enabled.bind(move || {
            player.with(|player| player.as_ref().is_some_and(|player| player.can_go_next))
        }));
        cloned!(mpris, player => next.clicked.connect(move |()| {
            if let Some(id) = player_id(&player) {
                mpris.next(&id);
            }
        }))
        .detach();

        {
            let (padding, column_height, profile, button_size) = (
                padding.clone(),
                title_column.implicit_height.clone(),
                profile.clone(),
                button_size.clone(),
            );
            item.implicit_height.bind(move || {
                (padding.get() * 2.0
                    + f64::from(column_height.get())
                    + profile.dp(12.0)
                    + button_size.get()) as f32
            });
        }

        Rc::new(MediaCard {
            item,
            profile,
            player,
            has_art,
            content_color,
            entry,
            parts: CardParts {
                card,
                art,
                scrim,
                position_timer,
                title_column,
                app_row,
                app_icon,
                app_name,
                title,
                artist,
                title_tap,
                play_button,
                play_layer,
                play_ring,
                play_icon,
                play_hover,
                play_tap,
                controls,
                previous,
                progress,
                elapsed,
                track,
                track_fill,
                total,
                seek_tap,
                next,
                position_updates,
            },
        })
    }

    /// The texts shown: (app, title, artist, elapsed, total) (the tests' view of the card).
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn texts(&self) -> (String, String, String, String, String) {
        let parts = &self.parts;
        (
            parts.app_name.text.get_untracked(),
            parts.title.text.get_untracked(),
            parts.artist.text.get_untracked(),
            parts.elapsed.text.get_untracked(),
            parts.total.text.get_untracked(),
        )
    }

    /// The position timer runs.
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn position_timer_running(&self) -> bool {
        self.parts.position_timer.running.get_untracked()
    }

    /// The play button's, the progress track's and the two media buttons' items: (play, track, previous, next).
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn controls(&self) -> (Item, Item, Item, Item) {
        (
            self.parts.play_button.item.clone(),
            self.parts.track.item.clone(),
            self.parts.previous.item.clone(),
            self.parts.next.item.clone(),
        )
    }

    /// How often the position timer asked for the position.
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn position_updates(&self) -> u32 {
        self.parts.position_updates.get()
    }

    /// The width of the track's filled part.
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn progress_width(&self) -> f32 {
        self.parts.track_fill.width.get_untracked()
    }
}

/// `MediaButton`: previous or next.
#[allow(dead_code, reason = "the children are kept with the button")]
struct MediaButton {
    item: Item,
    icon: Prop<String>,
    clicked: Signal<()>,
    layer: Rectangle,
    ring: Rectangle,
    glyph: Rc<Icon>,
    hover: HoverHandler,
    tap: TapHandler,
}

impl MediaButton {
    fn new(
        shell: &Shell,
        profile: &Rc<ScreenProfile>,
        button_size: &Memo<f64>,
        content_color: &Memo<Color>,
        theme: &Rc<Theme>,
    ) -> Rc<MediaButton> {
        let item = Item::new();
        let icon_name = Prop::new(String::new());
        let clicked: Signal<()> = Signal::new();
        cloned!(button_size => item.width.bind(move || button_size.get() as f32));
        cloned!(button_size => item.height.bind(move || button_size.get() as f32));
        {
            let enabled = item.enabled.clone();
            item.opacity
                .bind(move || if enabled.get() { 1.0 } else { 0.38 });
        }
        {
            let enabled = item.enabled.clone();
            item.active_focus_on_tab().bind(move || enabled.get());
        }
        {
            let accessible = item.accessible();
            accessible.role.set(Role::Button);
            cloned!(icon_name => accessible.name.bind(move || {
                if icon_name.with(|name| name == "skip_next") { "Next".to_owned() } else { "Previous".to_owned() }
            }));
        }
        cloned!(clicked => item.on_key(move |event| {
            if is_press(event) && (event.keysym == Keysym::SPACE || event.keysym == Keysym::RETURN) {
                clicked.emit(());
                return true;
            }
            false
        }))
        .detach();
        let layer = Rectangle::new();
        item.add_child(&layer);
        layer.anchors().fill(Some(&item));
        {
            let width = layer.width.clone();
            layer.radius.bind(move || width.get() / 2.0);
        }
        cloned!(content_color => layer.color.bind(move || content_color.get()));
        let ring = Rectangle::new();
        item.add_child(&ring);
        ring.anchors().fill(Some(&item));
        {
            let width = ring.width.clone();
            ring.radius.bind(move || width.get() / 2.0);
        }
        ring.color.set(Color::TRANSPARENT);
        cloned!(profile => ring.border_width.bind(move || profile.dp(2.0) as f32));
        cloned!(theme => ring.border_color.bind(move || theme.secondary.get()));
        {
            let focus = item.active_focus();
            ring.visible.bind(move || focus.get());
        }
        let glyph = Icon::new(shell);
        item.add_child(&glyph.item);
        glyph.item.anchors().center_in(Some(&item));
        cloned!(icon_name => glyph.name.bind(move || icon_name.get()));
        cloned!(profile => glyph.size.bind(move || profile.dp(24.0)));
        cloned!(content_color => glyph.color.bind(move || content_color.get()));
        glyph.filled.set(true);
        let hover = HoverHandler::new(&item);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let tap = TapHandler::new(&item);
        cloned!(clicked => tap.tapped.connect(move |_| clicked.emit(()))).detach();
        state_layer(&layer, &tap, &hover);
        Rc::new(MediaButton {
            item,
            icon: icon_name,
            clicked,
            layer,
            ring,
            glyph,
            hover,
            tap,
        })
    }
}

/// A state layer's opacity: 0.12 pressed, 0.08 hovered.
fn state_layer(layer: &Rectangle, tap: &TapHandler, hover: &HoverHandler) {
    let (pressed, hovered) = (tap.pressed.clone(), hover.hovered.clone());
    layer.opacity.bind(move || {
        if pressed.get() {
            0.12
        } else if hovered.get() {
            0.08
        } else {
            0.0
        }
    });
}

/// `player?.isPlaying ?? false` (tracked).
fn is_playing(player: &Prop<Option<MediaPlayer>>) -> bool {
    player.with(|player| player.as_ref().is_some_and(MediaPlayer::is_playing))
}

/// The player's id (untracked).
fn player_id(player: &Prop<Option<MediaPlayer>>) -> Option<String> {
    hypertk::untracked(|| player.with(|player| player.as_ref().map(|player| player.id.clone())))
}

/// An art URL as an image source: a `file://` URL (percent-decoded) or an absolute path; `None` for anything else.
fn art_source(url: &str) -> Option<ImageSource> {
    if let Some(path) = url.strip_prefix("file://") {
        // `file://host/path`: only the local host's forms (`file:///path`, `file://localhost/path`) are files here.
        let path = path.strip_prefix("localhost").unwrap_or(path);
        if !path.starts_with('/') {
            return None;
        }
        return Some(ImageSource::Path(PathBuf::from(percent_decode(path))));
    }
    if url.starts_with('/') {
        return Some(ImageSource::Path(PathBuf::from(url)));
    }
    None
}

/// A URL path's percent escapes decoded (RFC 3986 section 2.1); malformed escapes stay as they are.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push((high << 4) | low);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A hexadecimal digit's value.
fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use hypertk::core::EventLoop;
    use hypertk::input::{Button, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::services::mpris::PlaybackState;

    const POINTER: &str =
        r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

    struct Fixture {
        event_loop: EventLoop,
        shell: Shell,
        window: HeadlessWindow,
        card: Rc<MediaCard>,
    }

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn player() -> MediaPlayer {
        MediaPlayer {
            id: "org.mpris.MediaPlayer2.test".to_owned(),
            identity: "Test Player".to_owned(),
            playback_state: PlaybackState::Paused,
            track_title: "Song".to_owned(),
            track_artist: "Band".to_owned(),
            length: 245.0,
            length_supported: true,
            position: 65.0,
            can_control: true,
            can_play: true,
            can_pause: true,
            can_toggle_playing: true,
            can_go_next: true,
            can_go_previous: false,
            can_seek: true,
            can_raise: true,
            ..MediaPlayer::default()
        }
    }

    fn fixture() -> Fixture {
        let event_loop = EventLoop::new().expect("an event loop");
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(POINTER.to_owned()),
            ..HeadlessOptions::default()
        });
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("DP-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let card = MediaCard::new(&shell, profile);
        window.content_item().add_child(&card.item);
        card.item.x.set(20.0);
        card.item.y.set(20.0);
        card.item.width.set(400.0);
        card.player.set(Some(player()));
        window.frame(ms(16));
        Fixture {
            event_loop,
            shell,
            window,
            card,
        }
    }

    fn center(item: &Item) -> Point {
        item.map_to_item(
            Point::new(
                item.width.get_untracked() / 2.0,
                item.height.get_untracked() / 2.0,
            ),
            None,
        )
    }

    fn click(f: &Fixture, at: Point, time: u64) {
        f.window
            .mouse(MotionAction::Down, Button::Primary, at, ms(time));
        f.window
            .mouse(MotionAction::Up, Button::Primary, at, ms(time + 40));
    }

    #[test]
    fn the_card_shows_the_track_and_the_player() {
        let f = fixture();
        // format_duration(65) = "1:05", format_duration(245) = "4:05".
        assert_eq!(
            f.card.texts(),
            (
                "Test Player".to_owned(),
                "Song".to_owned(),
                "Band".to_owned(),
                "1:05".to_owned(),
                "4:05".to_owned()
            )
        );
        assert!(!f.card.has_art.get(), "no art URL");
        assert_eq!(f.card.content_color.get(), f.shell.theme.surface_text.get());
        // Without a title: "Unknown track"; without a desktop entry the app is the identity.
        f.card.player.update(|player| {
            if let Some(player) = player {
                player.track_title.clear();
            }
        });
        assert_eq!(f.card.texts().1, "Unknown track");
        assert!(f.card.entry.get().is_none());
    }

    #[test]
    fn the_progress_is_the_position_over_the_length() {
        let f = fixture();
        let (_, track, _, _) = f.card.controls();
        f.window.frame(ms(32));
        let width = track.width.get();
        assert!(width > 0.0);
        let expected = width * (65.0 / 245.0) as f32;
        assert!((f.card.progress_width() - expected).abs() < 0.01);
        f.card.player.update(|player| {
            if let Some(player) = player {
                player.length_supported = false;
            }
        });
        assert_eq!(f.card.progress_width(), 0.0, "no length, no progress");
    }

    #[test]
    fn the_buttons_reach_the_player_when_it_allows_them() {
        let f = fixture();
        let mpris = &f.shell.services.mpris;
        let (play, track, previous, next) = f.card.controls();
        // The play button's top, above the controls' row (which a card without fonts lays over the rest of it).
        let play_top = play.map_to_item(Point::new(8.0, 4.0), None);
        click(&f, play_top, 100);
        click(&f, center(&next), 600);
        // Previous is disabled (canGoPrevious false): a click does nothing.
        click(&f, center(&previous), 1100);
        // A click at the track's middle seeks to half the length.
        let middle = track.map_to_item(
            Point::new(
                track.width.get_untracked() / 2.0,
                track.height.get_untracked() / 2.0,
            ),
            None,
        );
        click(&f, middle, 1600);
        let recorded = mpris.recorded();
        assert_eq!(
            recorded[..2],
            [
                "toggle org.mpris.MediaPlayer2.test",
                "next org.mpris.MediaPlayer2.test"
            ]
        );
        assert_eq!(recorded.len(), 3);
        let seek: f64 = recorded[2]
            .strip_prefix("position org.mpris.MediaPlayer2.test ")
            .expect("a seek")
            .parse()
            .expect("seconds");
        assert!(
            (seek - 122.5).abs() < 245.0 / f64::from(track.width.get_untracked()),
            "{seek}"
        );
        assert_eq!(previous.opacity.get(), 0.38);
    }

    #[test]
    fn a_tap_on_the_title_raises_the_player_and_closes_the_shade() {
        let f = fixture();
        f.shell.shell_state.shade_screen.set("DP-1".to_owned());
        let column = f.card.parts.title_column.item.clone();
        if column.height.get() <= 0.0 {
            println!("skipped: no fonts, the title has no height to tap");
            return;
        }
        click(&f, center(&column), 100);
        assert_eq!(
            f.shell.services.mpris.recorded(),
            ["raise org.mpris.MediaPlayer2.test"]
        );
        assert_eq!(f.shell.shell_state.shade_screen.get(), "");
    }

    #[test]
    fn the_position_timer_runs_while_playing_and_shown() {
        let f = fixture();
        assert!(!f.card.position_timer_running(), "paused");
        f.card.player.update(|player| {
            if let Some(player) = player {
                player.playback_state = PlaybackState::Playing;
            }
        });
        assert!(f.card.position_timer_running());
        let deadline = Instant::now() + Duration::from_millis(1150);
        while Instant::now() < deadline {
            f.event_loop
                .dispatch(Some(Duration::from_millis(10)))
                .expect("the loop");
        }
        assert_eq!(f.card.position_updates(), 1, "once a second");
        f.card.item.visible.set(false);
        assert!(!f.card.position_timer_running(), "hidden");
    }

    #[test]
    fn art_urls_are_files() {
        assert_eq!(
            art_source("file:///tmp/a%20b.png"),
            Some(ImageSource::Path(PathBuf::from("/tmp/a b.png")))
        );
        assert_eq!(
            art_source("file://localhost/srv/c.jpg"),
            Some(ImageSource::Path(PathBuf::from("/srv/c.jpg")))
        );
        assert_eq!(
            art_source("/srv/d.png"),
            Some(ImageSource::Path(PathBuf::from("/srv/d.png")))
        );
        assert_eq!(art_source("https://example.org/e.png"), None);
        assert_eq!(art_source(""), None);
        assert_eq!(percent_decode("100%"), "100%");
    }
}
