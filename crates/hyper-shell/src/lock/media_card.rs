// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/MediaCard.qml
// See LICENSES/Apache-2.0.txt.
//
// The media player on the lock screen, after Android's collapsed media card (SystemUI res/values/dimens.xml:
// qs_media_session_height_collapsed 128 dp, qs_media_padding 16 dp, qs_media_album_radius 14 dp,
// qs_media_info_spacing 8 dp): the album art behind a scrim, the title and the artist, and previous, play or pause,
// next. It works while locked, as on Android.
//
// PORT: `MprisPlayer` is the MPRIS adapter's `MediaPlayer` snapshot (`services::mpris`), its actions the adapter's
// `previous`, `toggle_playing`, `next` with the player's id; the buttons' `Repeater` over a JS array is three fixed
// buttons. The `RowLayout` and `ColumnLayout` are laid out here (`row_layout`): the buttons at the end, the column of
// texts filling the rest, everything centred vertically. Each button's `MouseArea` is a `TapHandler` (enabled with the
// button), its `HoverHandler` gives the pointing hand.
//
// Owner: p4-lock (docs/SHELL-P4.md).

use std::path::PathBuf;
use std::rc::Rc;

use hypertk::core::geom::Color;
use hypertk::image::ImageSource;
use hypertk::input::CursorShape;
use hypertk::scene::FillMode;
use hypertk::text::Elide;
use hypertk::{HoverHandler, Image, ImageStatus, Item, Memo, Prop, Rectangle, TapHandler, Text};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::services::mpris::MediaPlayer;
use crate::widgets::icon::{self, Icon, MEDIUM, pixel_size};

/// `implicitHeight` in dp (qs_media_session_height_collapsed).
pub const HEIGHT_DP: f64 = 128.0;
/// `padding` in dp.
pub const PADDING_DP: f64 = 16.0;
/// The card's `radius` in dp.
pub const RADIUS_DP: f64 = 24.0;

/// One of the card's three buttons (the QML's model entries).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaButton {
    pub icon: &'static str,
    pub enabled: bool,
    pub primary: bool,
}

/// The buttons for a player: previous (`canGoPrevious`), play or pause (`isPlaying`, `canTogglePlaying`, primary),
/// next (`canGoNext`).
pub fn buttons(player: Option<&MediaPlayer>) -> [MediaButton; 3] {
    let playing = player.is_some_and(MediaPlayer::is_playing);
    [
        MediaButton {
            icon: "skip_previous",
            enabled: player.is_some_and(|p| p.can_go_previous),
            primary: false,
        },
        MediaButton {
            icon: if playing { "pause" } else { "play_arrow" },
            enabled: player.is_some_and(|p| p.can_toggle_playing),
            primary: true,
        },
        MediaButton {
            icon: "skip_next",
            enabled: player.is_some_and(|p| p.can_go_next),
            primary: false,
        },
    ]
}

/// One button: its rectangle, icon and handlers.
#[allow(
    dead_code,
    reason = "the button's children and handlers live as long as the card; the tests read them"
)]
struct ButtonItem {
    rect: Rectangle,
    icon: Rc<Icon>,
    hover: HoverHandler,
    tap: TapHandler,
}

/// The lock screen's media card (`MediaCard.qml`).
#[allow(
    dead_code,
    reason = "members of the QML file's interface (docs/SHELL-P4.md), read by its tests and later phases"
)]
pub struct MediaCard {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `player`.
    pub player: Prop<Option<MediaPlayer>>,
    /// `buttonSize`: 48 dp on a touch-first screen, else 40 dp.
    pub button_size: Memo<f64>,
    card: Rectangle,
    art: Image,
    identity: Text,
    title: Text,
    artist: Text,
    buttons: Vec<ButtonItem>,
}

impl MediaCard {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, parent: &Item) -> Rc<MediaCard> {
        let theme = shell.theme.clone();
        let card = Rectangle::new();
        parent.add_child(&card);
        let item = card.item.clone();
        let player: Prop<Option<MediaPlayer>> = Prop::new(None);
        let button_size = {
            let profile = profile.clone();
            Memo::new(move || {
                if profile.touch_first.get() {
                    profile.dp(48.0)
                } else {
                    profile.dp(40.0)
                }
            })
        };
        {
            let profile = profile.clone();
            item.implicit_height
                .bind(move || profile.dp(HEIGHT_DP) as f32);
        }
        {
            let implicit = item.implicit_height.clone();
            item.height.bind(move || implicit.get());
        }
        {
            let profile = profile.clone();
            card.radius
                .bind(move || profile.surface_radius(RADIUS_DP) as f32);
        }
        {
            let theme = theme.clone();
            card.color.bind(move || theme.surface_container_high.get());
        }
        item.clip.set(true);

        let art = Image::new();
        item.add_child(&art);
        art.anchors().fill(Some(&item));
        art.fill_mode.set(FillMode::PreserveAspectCrop);
        {
            let player = player.clone();
            art.source.bind(move || {
                player.with(|player| {
                    player
                        .as_ref()
                        .and_then(|player| art_source(&player.track_art_url))
                })
            });
        }
        {
            let status = art.status.clone();
            art.visible.bind(move || status.get() == ImageStatus::Ready);
        }
        let scrim = Rectangle::new();
        item.add_child(&scrim);
        scrim.anchors().fill(Some(&item));
        {
            let visible = art.visible.clone();
            scrim.visible.bind(move || visible.get());
        }
        {
            let theme = theme.clone();
            scrim
                .color
                .bind(move || Theme::with_alpha(theme.surface_container_high.get(), 0.72));
        }

        let text_of = |size_dp: f64, color: fn(&Theme) -> Color| {
            let text = icon::text(shell);
            item.add_child(&text);
            {
                let theme = theme.clone();
                text.color.bind(move || color(&theme));
            }
            {
                let profile = profile.clone();
                text.font_size.bind(move || pixel_size(profile.dp(size_dp)));
            }
            text.elide.set(Elide::End);
            text
        };
        let identity = text_of(12.0, |theme| theme.surface_variant_text.get());
        {
            let player = player.clone();
            identity.text.bind(move || {
                player.with(|player| {
                    player
                        .as_ref()
                        .map(|p| p.identity.clone())
                        .unwrap_or_default()
                })
            });
        }
        let title = text_of(16.0, |theme| theme.surface_text.get());
        title.font_weight.set(MEDIUM);
        {
            let player = player.clone();
            title.text.bind(move || {
                player.with(|player| {
                    player
                        .as_ref()
                        .map(|p| p.track_title.clone())
                        .filter(|title| !title.is_empty())
                        .unwrap_or_else(|| "Unknown title".to_owned())
                })
            });
        }
        let artist = text_of(14.0, |theme| theme.surface_variant_text.get());
        {
            let player = player.clone();
            artist.text.bind(move || {
                player.with(|player| {
                    player
                        .as_ref()
                        .map(|p| p.track_artist.clone())
                        .unwrap_or_default()
                })
            });
        }
        {
            let text = artist.text.clone();
            artist.visible.bind(move || !text.with(String::is_empty));
        }

        let models = {
            let player = player.clone();
            Memo::new(move || player.with(|player| buttons(player.as_ref())))
        };
        let mut button_items = Vec::new();
        for slot in 0..3 {
            let rect = Rectangle::new();
            item.add_child(&rect);
            {
                let size = button_size.clone();
                rect.width.bind(move || size.get() as f32);
            }
            {
                let size = button_size.clone();
                rect.height.bind(move || size.get() as f32);
            }
            {
                let (models, profile, width) =
                    (models.clone(), profile.clone(), rect.width.clone());
                rect.radius.bind(move || {
                    if models.with(|models| models[slot].primary) {
                        profile.surface_radius(16.0) as f32
                    } else {
                        width.get() / 2.0
                    }
                });
            }
            let hover = HoverHandler::new(&rect);
            hover.cursor_shape.set(Some(CursorShape::Pointer));
            {
                let (models, theme, hovered) =
                    (models.clone(), theme.clone(), hover.hovered.clone());
                rect.color.bind(move || {
                    if models.with(|models| models[slot].primary) {
                        theme.primary.get()
                    } else if hovered.get() {
                        Theme::with_alpha(theme.surface_text.get(), 0.08)
                    } else {
                        Color::TRANSPARENT
                    }
                });
            }
            {
                let models = models.clone();
                rect.opacity.bind(move || {
                    if models.with(|models| models[slot].enabled) {
                        1.0
                    } else {
                        0.38
                    }
                });
            }
            let icon = Icon::new(shell);
            rect.add_child(&icon.item);
            icon.item.anchors().center_in(Some(&rect));
            {
                let models = models.clone();
                icon.name
                    .bind(move || models.with(|models| models[slot].icon.to_owned()));
            }
            {
                let profile = profile.clone();
                icon.size.bind(move || profile.dp(24.0));
            }
            icon.filled.set(true);
            {
                let (models, theme) = (models.clone(), theme.clone());
                icon.color.bind(move || {
                    if models.with(|models| models[slot].primary) {
                        theme.primary_text.get()
                    } else {
                        theme.surface_text.get()
                    }
                });
            }
            let tap = TapHandler::new(&rect);
            {
                let models = models.clone();
                tap.enabled
                    .bind(move || models.with(|models| models[slot].enabled));
            }
            {
                let (player, mpris) = (player.clone(), shell.services.mpris.clone());
                tap.tapped
                    .connect(move |_| {
                        let Some(id) = player.with(|player| player.as_ref().map(|p| p.id.clone()))
                        else {
                            return;
                        };
                        match slot {
                            0 => mpris.previous(&id),
                            1 => mpris.toggle_playing(&id),
                            _ => mpris.next(&id),
                        }
                    })
                    .detach();
            }
            button_items.push(ButtonItem {
                rect,
                icon,
                hover,
                tap,
            });
        }

        // The row: the texts' column fills what the three buttons leave; all of it centred vertically. The column's
        // place and width depend on no text's height (a text's height follows its width), its texts' y on them.
        let row = {
            let (width, height, profile, button_size) = (
                item.width.clone(),
                item.height.clone(),
                profile.clone(),
                button_size.clone(),
            );
            Memo::new(move || {
                row_layout(
                    f64::from(width.get()),
                    f64::from(height.get()),
                    profile.dp(PADDING_DP),
                    profile.dp(8.0),
                    profile.dp(4.0),
                    button_size.get(),
                    &[],
                )
            })
        };
        let text_y = {
            let (width, height, profile, button_size) = (
                item.width.clone(),
                item.height.clone(),
                profile.clone(),
                button_size.clone(),
            );
            let texts = [
                identity.item.clone(),
                title.item.clone(),
                artist.item.clone(),
            ];
            Memo::new(move || {
                let heights: Vec<(bool, f64)> = texts
                    .iter()
                    .map(|text| (text.visible.get(), f64::from(text.implicit_height.get())))
                    .collect();
                row_layout(
                    f64::from(width.get()),
                    f64::from(height.get()),
                    profile.dp(PADDING_DP),
                    profile.dp(8.0),
                    profile.dp(4.0),
                    button_size.get(),
                    &heights,
                )
                .text_y
            })
        };
        for (slot, text) in [&identity, &title, &artist].into_iter().enumerate() {
            {
                let row = row.clone();
                text.x.bind(move || row.with(|row| row.column_x) as f32);
            }
            {
                let row = row.clone();
                text.width
                    .bind(move || row.with(|row| row.column_width) as f32);
            }
            {
                let text_y = text_y.clone();
                text.y.bind(move || text_y.with(|y| y[slot]) as f32);
            }
        }
        for (slot, button) in button_items.iter().enumerate() {
            {
                let row = row.clone();
                button
                    .rect
                    .x
                    .bind(move || row.with(|row| row.button_x[slot]) as f32);
            }
            {
                let row = row.clone();
                button
                    .rect
                    .y
                    .bind(move || row.with(|row| row.button_y) as f32);
            }
        }

        Rc::new(MediaCard {
            item,
            profile,
            player,
            button_size,
            card,
            art,
            identity,
            title,
            artist,
            buttons: button_items,
        })
    }
}

/// An art URL as an image source (`Image.source` of `trackArtUrl`): a local `file://` URL (percent-decoded) or an
/// absolute path; `None` for anything else (the image loader reads files only), as the shade's media card reads it.
fn art_source(url: &str) -> Option<ImageSource> {
    if let Some(path) = url.strip_prefix("file://") {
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
    let hex = |byte: u8| (byte as char).to_digit(16).map(|digit| digit as u8);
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

/// Where the card's parts stand.
#[derive(Clone, Debug, Default, PartialEq)]
struct RowLayout {
    column_x: f64,
    column_width: f64,
    /// The y of the identity, the title and the artist.
    text_y: [f64; 3],
    button_x: [f64; 3],
    button_y: f64,
}

/// The `RowLayout` (margins `padding`, `spacing`) of a column filling the width and three buttons of `button` px, the
/// column's texts (visible, height) `column_spacing` apart; everything centred vertically.
fn row_layout(
    width: f64,
    height: f64,
    padding: f64,
    spacing: f64,
    column_spacing: f64,
    button: f64,
    texts: &[(bool, f64)],
) -> RowLayout {
    let inner_height = height - 2.0 * padding;
    let column_width = (width - 2.0 * padding - 3.0 * (button + spacing)).max(0.0);
    let visible: Vec<f64> = texts
        .iter()
        .filter(|(visible, _)| *visible)
        .map(|(_, height)| *height)
        .collect();
    let column_height =
        visible.iter().sum::<f64>() + column_spacing * (visible.len().saturating_sub(1)) as f64;
    let mut y = padding + (inner_height - column_height) / 2.0;
    let mut text_y = [0.0; 3];
    for (slot, (shown, text_height)) in texts.iter().enumerate().take(3) {
        text_y[slot] = y;
        if *shown {
            y += text_height + column_spacing;
        }
    }
    let first_button = padding + column_width + spacing;
    RowLayout {
        column_x: padding,
        column_width,
        text_y,
        button_x: [
            first_button,
            first_button + button + spacing,
            first_button + 2.0 * (button + spacing),
        ],
        button_y: padding + (inner_height - button) / 2.0,
    }
}

#[cfg(test)]
mod tests {
    use hypertk::core::geom::Size as WindowSize;
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;
    use std::time::Duration;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::services::mpris::PlaybackState;

    fn player(state: PlaybackState) -> MediaPlayer {
        MediaPlayer {
            id: "org.mpris.MediaPlayer2.player".into(),
            identity: "Player".into(),
            playback_state: state,
            track_title: "Song".into(),
            track_artist: "Band".into(),
            can_go_previous: true,
            can_toggle_playing: true,
            can_go_next: false,
            ..MediaPlayer::default()
        }
    }

    #[test]
    fn buttons_follow_the_player() {
        let none = buttons(None);
        assert_eq!(none[1].icon, "play_arrow");
        assert!(none.iter().all(|button| !button.enabled));
        let playing = buttons(Some(&player(PlaybackState::Playing)));
        assert_eq!(
            playing,
            [
                MediaButton {
                    icon: "skip_previous",
                    enabled: true,
                    primary: false
                },
                MediaButton {
                    icon: "pause",
                    enabled: true,
                    primary: true
                },
                MediaButton {
                    icon: "skip_next",
                    enabled: false,
                    primary: false
                },
            ]
        );
        assert_eq!(
            buttons(Some(&player(PlaybackState::Paused)))[1].icon,
            "play_arrow"
        );
    }

    #[test]
    fn art_urls_are_files() {
        assert_eq!(
            art_source("file:///tmp/a%20b.png"),
            Some(ImageSource::Path(PathBuf::from("/tmp/a b.png")))
        );
        assert_eq!(
            art_source("file://localhost/art.jpg"),
            Some(ImageSource::Path(PathBuf::from("/art.jpg")))
        );
        assert_eq!(
            art_source("/art.jpg"),
            Some(ImageSource::Path(PathBuf::from("/art.jpg")))
        );
        assert_eq!(art_source("https://example.org/art.jpg"), None);
        assert_eq!(art_source(""), None);
        assert_eq!(percent_decode("%4"), "%4");
    }

    #[test]
    fn the_row_lays_out_the_texts_and_buttons() {
        // 400 wide, 128 high, 16 padding, 8 spacing, 40 px buttons: the column is 400 - 32 - 3 * 48 = 224 wide.
        let layout = row_layout(
            400.0,
            128.0,
            16.0,
            8.0,
            4.0,
            40.0,
            &[(true, 15.0), (true, 20.0), (false, 18.0)],
        );
        assert_eq!(layout.column_x, 16.0);
        assert_eq!(layout.column_width, 224.0);
        // The column of 15 + 4 + 20 = 39 centred in 96: from 16 + 28.5.
        assert_eq!(layout.text_y, [44.5, 63.5, 87.5]);
        assert_eq!(layout.button_x, [248.0, 296.0, 344.0]);
        assert_eq!(layout.button_y, 44.0);
    }

    #[test]
    fn the_card_shows_the_player_and_its_buttons_act() {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(r#"{"pointer": true, "touch": false}"#.into()),
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 800.0, 1.0));
        let window = HeadlessWindow::new(WindowSize::new(1280.0, 800.0));
        let card = MediaCard::new(&shell, profile.clone(), &window.content_item());
        card.item.width.set(400.0);
        card.player.set(Some(player(PlaybackState::Playing)));
        window.frame(Duration::from_millis(16));
        assert_eq!(f64::from(card.item.height.get()), profile.dp(HEIGHT_DP));
        assert_eq!(f64::from(card.card.radius.get()), profile.dp(RADIUS_DP));
        assert_eq!(
            card.card.color.get(),
            shell.theme.surface_container_high.get()
        );
        assert!(!profile.touch_first.get());
        assert_eq!(card.button_size.get(), profile.dp(40.0));
        assert_eq!(card.identity.text.get(), "Player");
        assert_eq!(card.title.text.get(), "Song");
        assert_eq!(card.artist.text.get(), "Band");
        assert!(!card.art.visible.get());
        assert_eq!(card.buttons[1].icon.name.get(), "pause");
        assert_eq!(card.buttons[1].rect.color.get(), shell.theme.primary.get());
        assert_eq!(
            f64::from(card.buttons[1].rect.radius.get()),
            profile.dp(16.0)
        );
        assert_eq!(card.buttons[2].rect.opacity.get(), 0.38);
        assert!(!card.buttons[2].tap.enabled.get());
        // A click on play/pause toggles the player.
        let center = |button: &ButtonItem| {
            let rect = &button.rect;
            hypertk::core::geom::Point::new(
                rect.x.get() + rect.width.get() / 2.0,
                rect.y.get() + rect.height.get() / 2.0,
            )
        };
        let at = center(&card.buttons[1]);
        window.motion(
            MotionAction::Down,
            DeviceClass::Mouse,
            at,
            Duration::from_millis(100),
        );
        window.motion(
            MotionAction::Up,
            DeviceClass::Mouse,
            at,
            Duration::from_millis(150),
        );
        let at = center(&card.buttons[0]);
        window.motion(
            MotionAction::Down,
            DeviceClass::Mouse,
            at,
            Duration::from_millis(400),
        );
        window.motion(
            MotionAction::Up,
            DeviceClass::Mouse,
            at,
            Duration::from_millis(450),
        );
        assert_eq!(
            shell.services.mpris.recorded(),
            [
                "toggle org.mpris.MediaPlayer2.player",
                "previous org.mpris.MediaPlayer2.player"
            ]
        );
        // No title: "Unknown title"; no artist: hidden.
        card.player.set(Some(MediaPlayer {
            track_title: String::new(),
            track_artist: String::new(),
            ..player(PlaybackState::Paused)
        }));
        assert_eq!(card.title.text.get(), "Unknown title");
        assert!(!card.artist.visible.get());
        assert_eq!(card.buttons[1].icon.name.get(), "play_arrow");
    }
}
