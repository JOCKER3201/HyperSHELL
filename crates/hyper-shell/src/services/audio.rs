// hyper-shell, no QML counterpart: what the shell reads from Quickshell.Services.Pipewire (`defaultAudioSink`,
// `defaultAudioSource`, `nodes`, a node's `audio.volume` and `audio.muted`, `preferredDefaultAudioSink` and
// `preferredDefaultAudioSource`; PwObjectTracker), bound in P2 to PipeWire through hypertk-pipewire (docs/SHELL.md,
// "Services"). Used by the OSD, quick settings (the volume slider, the audio tiles and their details, Mic access) and
// the screen recorder.
//
// PORT: nodes are snapshots (`AudioNode`) in tracked props; a node's `audio` is the snapshot's `has_audio`, `volume`
// and `muted`, kept current for every device node and the defaults (what PwObjectTracker binds in the QML), so no
// tracker is needed. hypertk-pipewire's connection does not come back by itself: when PipeWire is not there or goes
// away, the adapter connects again every `RECONNECT_INTERVAL` (Quickshell's connection to PipeWire is retried too).
//
// Owner: p2-core.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::audio_devices;
use hypertk::core::EventLoop;
use hypertk::{App, Prop};
use hypertk_pipewire::{AudioChange, ConnectOptions, Core, Subscription};

/// How long the adapter waits before it connects to PipeWire again.
pub const RECONNECT_INTERVAL: Duration = Duration::from_secs(2);

/// A PipeWire node (Quickshell's `PwNode` with its `audio`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioNode {
    /// The node's global id: the adapter's methods take it.
    pub id: u32,
    /// `name` (`node.name`).
    pub name: String,
    /// `description` (`node.description`), "" when unset.
    pub description: String,
    /// `nickname` (`node.nick`), "" when unset.
    pub nickname: String,
    /// `properties` (the node's info props).
    pub properties: BTreeMap<String, String>,
    /// `isSink`: an audio sink, a duplex node or a playback stream (`Stream/Output/Audio`): hypertk-pipewire's
    /// `AudioNode::is_sink`, Quickshell's `Sink` flag.
    pub is_sink: bool,
    /// `isStream`: an application's stream, not a device.
    pub is_stream: bool,
    /// `audio !== null`: the node has volume and mute (its Props param came).
    pub has_audio: bool,
    /// `ready`: the node is bound and its params arrived.
    pub ready: bool,
    /// `audio.volume`, 0 to 1 and above (the mean of the channel volumes, cubic as Quickshell gives it).
    pub volume: f64,
    /// `audio.muted`.
    pub muted: bool,
}

impl AudioNode {
    /// As `audioDevices.js` takes a node.
    pub fn to_logic(&self, is_default: bool) -> audio_devices::Node {
        audio_devices::Node {
            name: self.name.clone(),
            description: (!self.description.is_empty()).then(|| self.description.clone()),
            nickname: (!self.nickname.is_empty()).then(|| self.nickname.clone()),
            properties: self.properties.clone(),
            is_sink: self.is_sink,
            is_stream: self.is_stream,
            audio: self.has_audio,
            is_default,
        }
    }

    /// The snapshot of a node of hypertk-pipewire's model.
    pub fn from_service(node: &hypertk_pipewire::AudioNode) -> AudioNode {
        AudioNode {
            id: node.id,
            name: node.name.clone(),
            description: node.description.clone(),
            nickname: node.nickname.clone(),
            properties: node
                .properties
                .iter()
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect(),
            is_sink: node.is_sink(),
            is_stream: node.is_stream(),
            has_audio: node.volume.is_some(),
            ready: node.ready,
            volume: node
                .volume
                .as_ref()
                .map_or(0.0, |volume| f64::from(volume.volume())),
            muted: node.volume.as_ref().is_some_and(|volume| volume.muted),
        }
    }
}

/// The props' values at a moment: available, the nodes, the default sink and source.
type Snapshot = (bool, Vec<AudioNode>, Option<AudioNode>, Option<AudioNode>);

/// What the adapter is bound to.
enum Backend {
    /// Tests: requests are recorded.
    Headless,
    /// Not connected (yet, or PipeWire went away): requests are dropped.
    Disconnected,
    /// The audio model on the session's PipeWire.
    Service {
        audio: hypertk_pipewire::Audio,
        _subscription: Subscription,
    },
}

/// The audio of the session. Without PipeWire (or headless): no nodes and no defaults.
pub struct Audio {
    /// Connected to the session's PipeWire.
    pub available: Prop<bool>,
    /// `Pipewire.nodes`: every node, in the registry's order.
    pub nodes: Prop<Vec<AudioNode>>,
    /// `Pipewire.defaultAudioSink`, with its audio.
    pub default_sink: Prop<Option<AudioNode>>,
    /// `Pipewire.defaultAudioSource`, with its audio.
    pub default_source: Prop<Option<AudioNode>>,
    recorded: RefCell<Vec<String>>,
    backend: RefCell<Backend>,
    /// How to reach PipeWire again (`connect`); `None` for an adapter bound by a test.
    options: RefCell<Option<ConnectOptions>>,
    /// A connection failure was logged (later ones go to the debug log).
    warned: Cell<bool>,
}

impl Audio {
    /// Connected to the session's PipeWire (`PIPEWIRE_RUNTIME_DIR`, else `XDG_RUNTIME_DIR`; `PIPEWIRE_REMOTE`), on the
    /// loop; reconnects when PipeWire restarts.
    pub fn connect(app: &App) -> Rc<Audio> {
        let audio = Audio::with_backend(Backend::Disconnected);
        *audio.options.borrow_mut() = Some(ConnectOptions::from_env());
        let _ = app;
        audio.try_connect();
        audio
    }

    /// Without backend: tests set the props and read `recorded`.
    pub fn headless() -> Rc<Audio> {
        Audio::with_backend(Backend::Headless)
    }

    fn with_backend(backend: Backend) -> Rc<Audio> {
        Rc::new(Audio {
            available: Prop::new(false),
            nodes: Prop::new(Vec::new()),
            default_sink: Prop::new(None),
            default_source: Prop::new(None),
            recorded: RefCell::new(Vec::new()),
            backend: RefCell::new(backend),
            options: RefCell::new(None),
            warned: Cell::new(false),
        })
    }

    /// Connected to the PipeWire of `options` (tests: a private daemon's socket), reconnecting as `connect` does.
    #[allow(dead_code, reason = "the tests connect to a private daemon")]
    pub fn connect_with(options: ConnectOptions) -> Rc<Audio> {
        let audio = Audio::with_backend(Backend::Disconnected);
        *audio.options.borrow_mut() = Some(options);
        audio.try_connect();
        audio
    }

    /// One connection attempt; a failure tries again after `RECONNECT_INTERVAL`.
    fn try_connect(self: &Rc<Self>) {
        let Some(options) = self.options.borrow().clone() else {
            return;
        };
        match Core::connect(&options) {
            Ok(core) => {
                self.warned.set(false);
                let audio = hypertk_pipewire::Audio::new(&core);
                Audio::bind(self, audio);
            }
            Err(error) => {
                if self.warned.replace(true) {
                    log::debug!("audio: {error}");
                } else {
                    log::warn!("audio: {error}");
                }
                self.reconnect_later();
            }
        }
    }

    /// Connects again after `RECONNECT_INTERVAL`, while the adapter lives.
    fn reconnect_later(self: &Rc<Self>) {
        let Some(event_loop) = EventLoop::current() else {
            return;
        };
        let weak = Rc::downgrade(self);
        event_loop
            .spawn_local(async move {
                hypertk::core::sleep(RECONNECT_INTERVAL).await;
                if let Some(audio) = weak.upgrade()
                    && matches!(*audio.backend.borrow(), Backend::Disconnected)
                {
                    audio.try_connect();
                }
            })
            .detach();
    }

    /// Follows `audio`'s model.
    fn bind(this: &Rc<Audio>, audio: hypertk_pipewire::Audio) {
        let weak: Weak<Audio> = Rc::downgrade(this);
        let subscription = audio.subscribe(move |change| {
            let Some(adapter) = weak.upgrade() else {
                return;
            };
            if *change == AudioChange::Disconnected {
                *adapter.backend.borrow_mut() = Backend::Disconnected;
                adapter.show(None);
                adapter.reconnect_later();
            } else {
                adapter.sync();
            }
        });
        *this.backend.borrow_mut() = Backend::Service {
            audio,
            _subscription: subscription,
        };
        this.sync();
    }

    /// The model into the props.
    fn sync(&self) {
        let snapshot = match &*self.backend.borrow() {
            Backend::Service { audio, .. } => Some((
                audio.is_ready() && audio.core().is_connected(),
                audio.nodes().iter().map(AudioNode::from_service).collect(),
                audio.default_sink().as_ref().map(AudioNode::from_service),
                audio.default_source().as_ref().map(AudioNode::from_service),
            )),
            _ => None,
        };
        self.show(snapshot);
    }

    /// Sets the props (`None`: no PipeWire).
    fn show(&self, snapshot: Option<Snapshot>) {
        let (available, nodes, sink, source) = snapshot.unwrap_or((false, Vec::new(), None, None));
        hypertk::batch(|| {
            self.available.set(available);
            self.nodes.set(nodes);
            self.default_sink.set(sink);
            self.default_source.set(source);
        });
    }

    /// Records a request of a headless adapter; `false` when the adapter has a backend.
    fn record(&self, line: impl FnOnce() -> String) -> bool {
        if matches!(*self.backend.borrow(), Backend::Headless) {
            self.recorded.borrow_mut().push(line());
            return true;
        }
        false
    }

    /// Runs a request on the model; its failure is logged.
    fn request(
        &self,
        what: impl FnOnce(&hypertk_pipewire::Audio) -> Result<(), hypertk_pipewire::Error>,
    ) {
        let audio = match &*self.backend.borrow() {
            Backend::Service { audio, .. } => audio.clone(),
            _ => {
                log::debug!("audio: PipeWire is not connected");
                return;
            }
        };
        if let Err(error) = what(&audio) {
            log::warn!("audio: {error}");
        }
    }

    /// `node.audio.volume = volume` (0 to 1, cubic): every channel scaled so that their mean becomes `volume`
    /// (hypertk-pipewire's `Audio::set_volume`, Quickshell's `setAverageVolume`). Headless: records
    /// `volume <id> <volume>`.
    pub fn set_volume(&self, node: u32, volume: f64) {
        if self.record(|| format!("volume {node} {volume}")) {
            return;
        }
        self.request(|audio| audio.set_volume(node, volume.max(0.0) as f32));
    }

    /// `node.audio.muted = muted`. Headless: records `mute <id> <muted>`.
    pub fn set_muted(&self, node: u32, muted: bool) {
        if self.record(|| format!("mute {node} {muted}")) {
            return;
        }
        self.request(|audio| audio.set_muted(node, muted));
    }

    /// `Pipewire.preferredDefaultAudioSink = node` (the `default.configured.audio.sink` metadata). Headless: records
    /// `default-sink <id>`.
    pub fn set_default_sink(&self, node: u32) {
        if self.record(|| format!("default-sink {node}")) {
            return;
        }
        self.request(|audio| match audio.node(node) {
            Some(found) => audio.set_default_sink(&found.name),
            None => Err(hypertk_pipewire::Error::NotFound(node)),
        });
    }

    /// `Pipewire.preferredDefaultAudioSource = node`. Headless: records `default-source <id>`.
    pub fn set_default_source(&self, node: u32) {
        if self.record(|| format!("default-source {node}")) {
            return;
        }
        self.request(|audio| match audio.node(node) {
            Some(found) => audio.set_default_source(&found.name),
            None => Err(hypertk_pipewire::Error::NotFound(node)),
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
