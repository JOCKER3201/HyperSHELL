// hyper-shell, no QML counterpart: what the shade's media card reads from Quickshell.Services.Mpris (`players` with
// `identity`, `desktopEntry`, `isPlaying`, `playbackState`, `trackTitle`, `trackArtist`, `trackArtUrl`, `length`,
// `lengthSupported`, `position`, the `can*` flags, `togglePlaying`, `next`, `previous`, `raise`, `position = ...`,
// `positionChanged()`), bound in P2 to hypertk-svc-system's MPRIS on the session bus (docs/SHELL.md, "Services").
//
// PORT: players are snapshots in one tracked list; the methods are the adapter's, by the player's id.
//
// Owner: p2-core.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hypertk::{App, Prop};
use hypertk_dbus::Bus;
use hypertk_svc_system::{MprisChange, Player, Subscription};

use crate::services::network::spawn_logged;

/// `MprisPlaybackState`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaybackState {
    #[default]
    Stopped,
    Playing,
    Paused,
}

/// A media player (Quickshell's `MprisPlayer`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaPlayer {
    /// The player's id for the adapter's methods (its bus name).
    pub id: String,
    pub identity: String,
    /// `desktopEntry` ("" when the player names none).
    pub desktop_entry: String,
    pub playback_state: PlaybackState,
    pub track_title: String,
    pub track_artist: String,
    /// `trackArtUrl` ("" for none).
    pub track_art_url: String,
    /// `length`, seconds.
    pub length: f64,
    pub length_supported: bool,
    /// `position`, seconds, as of the last update (`Mpris::update_position`).
    pub position: f64,
    pub can_control: bool,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_toggle_playing: bool,
    pub can_go_next: bool,
    pub can_go_previous: bool,
    pub can_seek: bool,
    pub can_raise: bool,
}

impl MediaPlayer {
    /// `isPlaying`.
    pub fn is_playing(&self) -> bool {
        self.playback_state == PlaybackState::Playing
    }

    /// The snapshot of a player of the service.
    fn from_service(player: &Player) -> MediaPlayer {
        let [
            can_control,
            can_play,
            can_pause,
            can_seek,
            can_go_next,
            can_go_previous,
        ] = player.capabilities();
        let length = player.length();
        MediaPlayer {
            id: player.bus_name(),
            identity: player.identity(),
            desktop_entry: player.desktop_entry(),
            playback_state: match player.playback_state() {
                hypertk_svc_system::PlaybackState::Playing => PlaybackState::Playing,
                hypertk_svc_system::PlaybackState::Paused => PlaybackState::Paused,
                hypertk_svc_system::PlaybackState::Stopped => PlaybackState::Stopped,
            },
            track_title: player.track_title(),
            track_artist: player.track_artist(),
            track_art_url: player.track_art_url(),
            length: length.map_or(0.0, |length| length.as_secs_f64()),
            length_supported: length.is_some(),
            position: player.position().as_secs_f64(),
            can_control,
            can_play,
            can_pause,
            can_toggle_playing: player.can_toggle_playing(),
            can_go_next,
            can_go_previous,
            can_seek,
            can_raise: player.root_capabilities().1,
        }
    }
}

/// What the adapter is bound to.
enum Backend {
    /// Tests: requests are recorded.
    Headless,
    /// Waiting for the session bus, or it failed.
    Pending,
    /// The players of the session bus, with a subscription per player.
    Service {
        _service: hypertk_svc_system::Mpris,
        _subscription: Subscription,
        players: Vec<(Player, Subscription)>,
    },
}

/// The session's media players. Without a session bus (or headless): none.
pub struct Mpris {
    /// `Mpris.players`, in the order they appeared.
    pub players: Prop<Vec<MediaPlayer>>,
    recorded: RefCell<Vec<String>>,
    backend: RefCell<Backend>,
}

impl Mpris {
    /// Following `org.mpris.MediaPlayer2.*` on the session bus.
    pub fn connect(app: &App) -> Rc<Mpris> {
        let mpris = Mpris::with_backend(Backend::Pending);
        let weak = Rc::downgrade(&mpris);
        app.event_loop()
            .spawn_local(async move {
                let bus = match Bus::session().await {
                    Ok(bus) => bus,
                    Err(error) => {
                        log::warn!("mpris: the session bus: {error}");
                        return;
                    }
                };
                match hypertk_svc_system::Mpris::new(&bus) {
                    Ok(service) => {
                        if let Some(mpris) = weak.upgrade() {
                            Mpris::bind(&mpris, service);
                        }
                    }
                    Err(error) => log::warn!("mpris: {error}"),
                }
            })
            .detach();
        mpris
    }

    /// Without backend: tests set `players` and read `recorded`.
    pub fn headless() -> Rc<Mpris> {
        Mpris::with_backend(Backend::Headless)
    }

    fn with_backend(backend: Backend) -> Rc<Mpris> {
        Rc::new(Mpris {
            players: Prop::new(Vec::new()),
            recorded: RefCell::new(Vec::new()),
            backend: RefCell::new(backend),
        })
    }

    /// Follows `service` (tests and `connect`).
    pub fn bind(this: &Rc<Mpris>, service: hypertk_svc_system::Mpris) {
        let weak: Weak<Mpris> = Rc::downgrade(this);
        let subscription = service.subscribe(move |change| {
            if let Some(mpris) = weak.upgrade() {
                match change {
                    MprisChange::Added(player) => mpris.follow(player),
                    MprisChange::Removed(player) => {
                        if let Backend::Service { players, .. } = &mut *mpris.backend.borrow_mut() {
                            players.retain(|(known, _)| known.bus_name() != player.bus_name());
                        }
                    }
                }
                mpris.sync();
            }
        });
        let existing = service.players();
        *this.backend.borrow_mut() = Backend::Service {
            _service: service,
            _subscription: subscription,
            players: Vec::new(),
        };
        for player in &existing {
            this.follow(player);
        }
        this.sync();
    }

    /// Keeps a player and follows its changes.
    fn follow(self: &Rc<Self>, player: &Player) {
        let weak = Rc::downgrade(self);
        let subscription = player.subscribe(move |_change| {
            if let Some(mpris) = weak.upgrade() {
                mpris.sync();
            }
        });
        if let Backend::Service { players, .. } = &mut *self.backend.borrow_mut() {
            players.retain(|(known, _)| known.bus_name() != player.bus_name());
            players.push((player.clone(), subscription));
        }
    }

    /// The players into the prop.
    fn sync(&self) {
        let snapshots: Vec<MediaPlayer> = match &*self.backend.borrow() {
            Backend::Service { players, .. } => players
                .iter()
                .map(|(player, _)| MediaPlayer::from_service(player))
                .collect(),
            _ => return,
        };
        self.players.set(snapshots);
    }

    /// The service's player of an id.
    fn player(&self, id: &str) -> Option<Player> {
        match &*self.backend.borrow() {
            Backend::Service { players, .. } => players
                .iter()
                .find(|(player, _)| player.bus_name() == id)
                .map(|(player, _)| player.clone()),
            _ => None,
        }
    }

    /// Records a request of a headless adapter; `false` when the adapter has a backend.
    fn record(&self, line: impl FnOnce() -> String) -> bool {
        if matches!(*self.backend.borrow(), Backend::Headless) {
            self.recorded.borrow_mut().push(line());
            return true;
        }
        false
    }

    /// `togglePlaying()`. Headless: records `toggle <id>`.
    pub fn toggle_playing(&self, player: &str) {
        if self.record(|| format!("toggle {player}")) {
            return;
        }
        if let Some(player) = self.player(player) {
            spawn_logged("mpris", async move { player.toggle_playing().await });
        }
    }

    /// `next()`. Headless: records `next <id>`.
    pub fn next(&self, player: &str) {
        if self.record(|| format!("next {player}")) {
            return;
        }
        if let Some(player) = self.player(player) {
            spawn_logged("mpris", async move { player.next().await });
        }
    }

    /// `previous()`. Headless: records `previous <id>`.
    pub fn previous(&self, player: &str) {
        if self.record(|| format!("previous {player}")) {
            return;
        }
        if let Some(player) = self.player(player) {
            spawn_logged("mpris", async move { player.previous().await });
        }
    }

    /// `raise()`. Headless: records `raise <id>`.
    pub fn raise(&self, player: &str) {
        if self.record(|| format!("raise {player}")) {
            return;
        }
        if let Some(player) = self.player(player) {
            spawn_logged("mpris", async move { player.raise().await });
        }
    }

    /// `position = seconds` (`SetPosition` of the current track). Headless: records `position <id> <seconds>`.
    pub fn set_position(&self, player: &str, seconds: f64) {
        if self.record(|| format!("position {player} {seconds}")) {
            return;
        }
        if let Some(player) = self.player(player) {
            let position = Duration::from_secs_f64(seconds.max(0.0));
            spawn_logged("mpris", async move { player.set_position(position).await });
        }
    }

    /// `positionChanged()`: the snapshot's `position` brought up to now (the runtime does not move it by itself).
    pub fn update_position(&self, player: &str) {
        let Some(service_player) = self.player(player) else {
            return;
        };
        let position = service_player.position().as_secs_f64();
        let updated: HashMap<String, f64> = HashMap::from([(player.to_owned(), position)]);
        self.players.update(|players| {
            for snapshot in players.iter_mut() {
                if let Some(position) = updated.get(&snapshot.id) {
                    snapshot.position = *position;
                }
            }
        });
    }

    /// Headless: the requests made, one line each, oldest first (taken).
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn recorded(&self) -> Vec<String> {
        std::mem::take(&mut *self.recorded.borrow_mut())
    }
}

#[cfg(test)]
mod tests;
