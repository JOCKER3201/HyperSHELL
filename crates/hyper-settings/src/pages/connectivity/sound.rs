// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/AudioTab.qml (the output and input device lists, the volume rows) and
//   quickshell/Modules/Settings/SoundsTab.qml (the system sounds: the sound theme dropdown and the toggles)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the Sound page of docs/SETTINGS.md section 5.4 on hypertk-pipewire's audio model (the page holds its own
// connection while the window lives; the shell's audio adapter keeps its model to itself); DMS's per-device cards
// become dropdowns of the default device, DMS's sound toggles are GNOME's `org.gnome.desktop.sound` keys, which
// libcanberra applications read. Each volume is one row: a slider with the mute button before it, as GNOME's panel
// has it (the row has no icon of its own: the button is the icon). GNOME's over-amplification key lets the sliders
// reach 150 %; its Fade and Subwoofer sliders are rows that say why they are off on a device without rear or
// low-frequency channels; the card's profile ("Configuration") goes through PipeWire's own tools (`cards.rs`: the audio
// model has no card objects). NOT ported: DMS's per-device extras (renaming a device, hiding it from the lists: they
// live in DMS's own settings file and plugin, not in PipeWire), Mono Audio (a downmix is a filter graph PipeWire has no
// setting for) and "Show virtual devices" (the lists hide monitors only; GNOME has no such option).
//
// Owner: settings-connectivity.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::path::Path;
use std::rc::{Rc, Weak};

use hypertk::core::Subscription;
use hypertk::dconf::Variant;
use hypertk::{Item, Memo, Prop};
use hypertk_pipewire::{
    Audio, AudioChange, AudioChannel, AudioNode, ConnectOptions, Core, DefaultNodes, NodeKind,
};

use crate::controls::{
    Control, ControlContext, ControlKind, Kit, Placement, TextRole, Unit, build,
};
use crate::data::KeyRef;
use crate::page::{Availability, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::services::Services;

use super::list::{Act, ActHandler, RowData, RowList, Trail};
use super::support::{
    ItemControl, PageState, Runner, Ui, describe, double_source, runner_of, state_of, ui_of,
};

pub mod cards;
use cards::{Card, CardTools};

/// The `org.gnome.desktop.sound` keys.
pub const EVENT_SOUNDS: &str = "/org/gnome/desktop/sound/event-sounds";
/// The sound theme key.
pub const THEME_NAME: &str = "/org/gnome/desktop/sound/theme-name";
/// The input feedback key.
pub const INPUT_FEEDBACK: &str = "/org/gnome/desktop/sound/input-feedback-sounds";

/// Over-amplification: sliders up to 150 %.
pub const ALLOW_ABOVE_100: &str = "/org/gnome/desktop/sound/allow-volume-above-100-percent";
/// The highest volume with over-amplification (cubic scale; 1.0 is 100 %).
pub const AMPLIFIED_MAX: f64 = 1.5;

/// The text of the page's unavailable state.
pub const NO_PIPEWIRE: &str = "PipeWire is not running";

// ---- the model --------------------------------------------------------------------------------------------------

/// An output or input device.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceView {
    /// The node's global id.
    pub id: u32,
    /// `node.name` (what the default is set by).
    pub name: String,
    /// The label: description, else nickname, else name.
    pub label: String,
    /// A Material Symbols name.
    pub icon: &'static str,
    /// The mean of the channels' cubic volumes, 0 to 1 and above.
    pub volume: f64,
    /// Muted.
    pub muted: bool,
    /// The node's volume is known.
    pub has_volume: bool,
    /// Exactly a left and a right channel: the balance applies.
    pub stereo: bool,
    /// Right louder (+1) or left louder (-1): `balance_of`.
    pub balance: f64,
    /// The device (card) the node belongs to.
    pub card: Option<u32>,
    /// Front louder (+1) or rear louder (-1): `fade_of`; `None` without both front and rear channels.
    pub fade: Option<f64>,
    /// The low-frequency channel's volume, when the node has one.
    pub subwoofer: Option<f64>,
}

/// An application's playback stream.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamView {
    /// The node's global id.
    pub id: u32,
    /// The application's name.
    pub app: String,
    /// What it plays (`media.name`), when it says.
    pub media: String,
    /// A Material Symbols name.
    pub icon: &'static str,
    /// The mean cubic volume.
    pub volume: f64,
    /// Muted.
    pub muted: bool,
    /// The stream's volume is known (without it nothing can be written).
    pub has_volume: bool,
}

/// What the Sound page shows.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SoundView {
    /// The outputs.
    pub sinks: Vec<DeviceView>,
    /// The inputs.
    pub sources: Vec<DeviceView>,
    /// The default output's node id.
    pub default_sink: Option<u32>,
    /// The default input's node id.
    pub default_source: Option<u32>,
    /// The playback streams.
    pub streams: Vec<StreamView>,
}

impl SoundView {
    /// The default output.
    pub fn sink(&self) -> Option<&DeviceView> {
        self.default_sink
            .and_then(|id| self.sinks.iter().find(|device| device.id == id))
    }

    /// The default input.
    pub fn source(&self) -> Option<&DeviceView> {
        self.default_source
            .and_then(|id| self.sources.iter().find(|device| device.id == id))
    }
}

/// The balance of two channel volumes: -1 (only left) to +1 (only right).
pub fn balance_of(left: f32, right: f32) -> f64 {
    let (left, right) = (f64::from(left), f64::from(right));
    if right >= left {
        if right <= 0.0 {
            0.0
        } else {
            1.0 - left / right
        }
    } else {
        right / left - 1.0
    }
}

/// The left and right volumes of a balance that keep the mean: the louder channel is the mean scaled so that the pair's
/// average stays, the other is attenuated by the balance.
pub fn channels_for(mean: f32, balance: f64) -> [f32; 2] {
    let mean = f64::from(mean.max(0.0));
    let balance = balance.clamp(-1.0, 1.0);
    if balance >= 0.0 {
        let loud = 2.0 * mean / (2.0 - balance);
        [(loud * (1.0 - balance)) as f32, loud as f32]
    } else {
        let loud = 2.0 * mean / (2.0 + balance);
        [loud as f32, (loud * (1.0 + balance)) as f32]
    }
}

/// The channel volumes after a balance change: [`channels_for`] the mean of the pair, scaled down (keeping the balance)
/// so that neither channel gets louder than 100 % or than the louder one was before. The louder channel of a pair at
/// full volume would otherwise be doubled on the cubic scale, eightfold in amplitude.
pub fn rebalanced(left: f32, right: f32, balance: f64) -> [f32; 2] {
    let [new_left, new_right] = channels_for((left + right) / 2.0, balance);
    let cap = left.max(right).max(1.0);
    let loudest = new_left.max(new_right);
    if loudest > cap {
        let scale = cap / loudest;
        [new_left * scale, new_right * scale]
    } else {
        [new_left, new_right]
    }
}

/// A node's label: its description, else its nickname, else its name.
pub fn label_of(node: &AudioNode) -> String {
    [&node.description, &node.nickname]
        .into_iter()
        .find(|text| !text.is_empty() && **text != node.name)
        .cloned()
        .unwrap_or_else(|| node.name.clone())
}

fn device_icon(node: &AudioNode, input: bool) -> &'static str {
    let mut properties = std::collections::BTreeMap::new();
    for key in ["device.form-factor", "device.bus"] {
        if let Some(value) = node.properties.get(key) {
            properties.insert(key.to_owned(), value.to_owned());
        }
    }
    let logic = hyper_shell_logic::core::audio_devices::Node {
        name: node.name.clone(),
        properties,
        ..Default::default()
    };
    hyper_shell_logic::core::audio_devices::device_icon(Some(&logic), input)
}

fn device_view(node: &AudioNode, input: bool) -> DeviceView {
    let volume = node.volume.as_ref();
    let channels = volume.map_or(&[][..], |volume| volume.channels.as_slice());
    let left = channels.iter().position(|c| *c == AudioChannel::FrontLeft);
    let right = channels.iter().position(|c| *c == AudioChannel::FrontRight);
    let stereo = channels.len() == 2 && left.is_some() && right.is_some();
    let balance = match (volume, left, right) {
        (Some(volume), Some(left), Some(right)) if stereo => balance_of(
            volume.channel_volumes.get(left).copied().unwrap_or(0.0),
            volume.channel_volumes.get(right).copied().unwrap_or(0.0),
        ),
        _ => 0.0,
    };
    let lfe = channels
        .iter()
        .position(|c| *c == AudioChannel::LowFrequency)
        .and_then(|at| volume?.channel_volumes.get(at).copied())
        .map(f64::from);
    DeviceView {
        id: node.id,
        name: node.name.clone(),
        label: label_of(node),
        icon: device_icon(node, input),
        volume: volume.map_or(0.0, |volume| f64::from(volume.volume())),
        muted: volume.is_some_and(|volume| volume.muted),
        has_volume: volume.is_some(),
        stereo,
        balance,
        card: node.device_id,
        fade: volume.and_then(|volume| fade_of(&volume.channel_volumes, channels)),
        subwoofer: lfe,
    }
}

/// The indices of the front and the rear channels (PulseAudio's groups: front left and right, centre and the two
/// front-of-centre channels; rear left, right and centre; the sides and the low-frequency channel are in neither).
fn fade_groups(channels: &[AudioChannel]) -> (Vec<usize>, Vec<usize>) {
    let mut front = Vec::new();
    let mut rear = Vec::new();
    for (at, channel) in channels.iter().enumerate() {
        match channel {
            AudioChannel::FrontLeft
            | AudioChannel::FrontRight
            | AudioChannel::FrontCenter
            | AudioChannel::FrontLeftCenter
            | AudioChannel::FrontRightCenter => front.push(at),
            AudioChannel::RearLeft | AudioChannel::RearRight | AudioChannel::RearCenter => {
                rear.push(at)
            }
            _ => {}
        }
    }
    (front, rear)
}

fn group_max(volumes: &[f32], group: &[usize]) -> f32 {
    group
        .iter()
        .filter_map(|at| volumes.get(*at))
        .fold(0.0, |most, volume| most.max(*volume))
}

/// The fade of channel volumes: +1 only the front plays, -1 only the rear, 0 equally loud (the louder group's loudest
/// channel against the other's); `None` without a front and a rear channel.
pub fn fade_of(volumes: &[f32], channels: &[AudioChannel]) -> Option<f64> {
    let (front, rear) = fade_groups(channels);
    if front.is_empty() || rear.is_empty() {
        return None;
    }
    Some(balance_of(
        group_max(volumes, &rear),
        group_max(volumes, &front),
    ))
}

/// The channel volumes after a fade change: the louder group keeps its loudest channel, the other group is attenuated
/// by the fade; every channel of a group is scaled by the same factor (so a balance inside the group stays).
pub fn faded(volumes: &[f32], channels: &[AudioChannel], fade: f64) -> Vec<f32> {
    let (front, rear) = fade_groups(channels);
    let mut out = volumes.to_vec();
    if front.is_empty() || rear.is_empty() {
        return out;
    }
    let fade = fade.clamp(-1.0, 1.0) as f32;
    let loudest = group_max(volumes, &front).max(group_max(volumes, &rear));
    let (front_target, rear_target) = if fade >= 0.0 {
        (loudest, loudest * (1.0 - fade))
    } else {
        (loudest * (1.0 + fade), loudest)
    };
    for (group, target) in [(&front, front_target), (&rear, rear_target)] {
        let old = group_max(volumes, group);
        for at in group {
            if let Some(volume) = out.get_mut(*at) {
                *volume = if old > 0.0 {
                    *volume * target / old
                } else {
                    target
                };
            }
        }
    }
    out
}

/// A fade in words: "Center", "Front 40 %", "Rear 25 %".
pub fn fade_text(fade: f64) -> String {
    let percent = (fade.abs() * 100.0).round();
    if percent < 1.0 {
        "Center".to_owned()
    } else if fade < 0.0 {
        format!("Rear {percent} %")
    } else {
        format!("Front {percent} %")
    }
}

/// The page's view of the audio graph: devices in announcement order (monitors left out), the defaults, and the
/// playback streams.
pub fn sound_view(nodes: &[AudioNode], defaults: &DefaultNodes) -> SoundView {
    let mut view = SoundView::default();
    for node in nodes {
        if node.is_monitor() {
            continue;
        }
        match node.kind {
            NodeKind::AudioSink => view.sinks.push(device_view(node, false)),
            NodeKind::AudioSource => view.sources.push(device_view(node, true)),
            NodeKind::AudioOutputStream => {
                let app = [&node.application_name, &node.description, &node.nickname]
                    .into_iter()
                    .find(|text| !text.is_empty())
                    .cloned()
                    .unwrap_or_else(|| node.name.clone());
                let volume = node.volume.as_ref();
                view.streams.push(StreamView {
                    id: node.id,
                    app,
                    media: node
                        .properties
                        .get("media.name")
                        .unwrap_or_default()
                        .to_owned(),
                    icon: "apps",
                    volume: volume.map_or(0.0, |volume| f64::from(volume.volume())),
                    muted: volume.is_some_and(|volume| volume.muted),
                    has_volume: volume.is_some(),
                });
            }
            _ => {}
        }
    }
    let default_of = |first: &Option<String>, second: &Option<String>, list: &[DeviceView]| {
        [first, second]
            .into_iter()
            .flatten()
            .find_map(|name| list.iter().find(|device| &device.name == name))
            .map(|device| device.id)
    };
    view.default_sink = default_of(
        &defaults.audio_sink,
        &defaults.configured_audio_sink,
        &view.sinks,
    );
    view.default_source = default_of(
        &defaults.audio_source,
        &defaults.configured_audio_source,
        &view.sources,
    );
    view
}

// ---- the state --------------------------------------------------------------------------------------------------

/// The cards of the default output and input devices (`None`: the device has none, or it was not read yet).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CardsView {
    /// The default output's card.
    pub output: Option<Card>,
    /// The default input's card.
    pub input: Option<Card>,
}

/// What reading and switching cards needs.
struct CardAccess {
    services: Rc<Services>,
    runner: Rc<dyn Runner>,
    tools: CardTools,
}

/// The Sound page's connection to PipeWire.
pub struct SoundState {
    ui: Rc<dyn Ui>,
    audio: RefCell<Option<Audio>>,
    subscription: RefCell<Option<Subscription>>,
    /// The highest volume the sliders reach: [`SoundState::max_volume`].
    limit: RefCell<Rc<dyn Fn() -> f64>>,
    access: RefCell<Option<Rc<CardAccess>>>,
    /// The card ids the last read was for (output, input).
    read_cards: Cell<(Option<u32>, Option<u32>)>,
    /// Whether PipeWire answers.
    pub availability: Prop<Availability>,
    /// What the page shows.
    pub view: Prop<SoundView>,
    /// The cards of the default devices.
    pub cards: Prop<CardsView>,
    this: Weak<SoundState>,
}

impl SoundState {
    /// A state that is not connected yet.
    pub fn new(ui: Rc<dyn Ui>) -> Rc<SoundState> {
        Rc::new_cyclic(|this| SoundState {
            ui,
            audio: RefCell::new(None),
            subscription: RefCell::new(None),
            limit: RefCell::new(Rc::new(|| 1.0)),
            access: RefCell::new(None),
            read_cards: Cell::new((None, None)),
            availability: Prop::new(Availability::Unavailable(NO_PIPEWIRE.to_owned())),
            view: Prop::new(SoundView::default()),
            cards: Prop::new(CardsView::default()),
            this: this.clone(),
        })
    }

    /// Where the highest volume comes from (a closure that reads tracked state: the over-amplification key).
    pub fn set_limit_source(&self, limit: impl Fn() -> f64 + 'static) {
        *self.limit.borrow_mut() = Rc::new(limit);
    }

    /// The highest volume a slider reaches: 1.0, or [`AMPLIFIED_MAX`] while over-amplification is allowed. Reads
    /// tracked state.
    pub fn max_volume(&self) -> f64 {
        let limit = self.limit.borrow().clone();
        limit()
    }

    /// Lets the state read and switch cards with `tools` through `runner`.
    pub fn set_card_access(
        &self,
        services: Rc<Services>,
        runner: Rc<dyn Runner>,
        tools: CardTools,
    ) {
        *self.access.borrow_mut() = Some(Rc::new(CardAccess {
            services,
            runner,
            tools,
        }));
        self.read_cards.set((None, None));
        self.refresh_cards();
    }

    /// Reads the card of the default output and input again when either device changed.
    fn refresh_cards(&self) {
        let Some(access) = self.access.borrow().clone() else {
            return;
        };
        let (output, input) = self.view.with(|view| {
            (
                view.sink().and_then(|device| device.card),
                view.source().and_then(|device| device.card),
            )
        });
        if self.read_cards.replace((output, input)) == (output, input) {
            return;
        }
        let weak = self.this.clone();
        access.services.clone().spawn(async move {
            let read = |id: Option<u32>| {
                let access = access.clone();
                async move {
                    match id {
                        Some(id) => cards::read_cards(&*access.runner, &access.tools, Some(id))
                            .await
                            .ok()
                            .and_then(|list| list.into_iter().find(|card| card.id == id)),
                        None => None,
                    }
                }
            };
            let (output_card, input_card) = (read(output).await, read(input).await);
            if let Some(state) = weak.upgrade() {
                state.cards.set(CardsView {
                    output: output_card,
                    input: input_card,
                });
            }
        });
    }

    /// Switches a card to a profile; the card is read again afterwards.
    pub fn set_card_profile(&self, card: u32, index: u32) {
        let Some(access) = self.access.borrow().clone() else {
            return;
        };
        let (weak, ui) = (self.this.clone(), self.ui.clone());
        access.services.clone().spawn(async move {
            if let Err(message) =
                cards::set_profile(&*access.runner, &access.tools, card, index).await
            {
                log::warn!("settings: sound: could not switch the profile: {message}");
                ui.toast(&format!("Could not switch the profile: {message}"));
            }
            if let Some(state) = weak.upgrade() {
                // The next refresh reads the card even though its id did not change.
                state.read_cards.set((None, None));
                state.refresh_cards();
            }
        });
    }

    /// Connects to PipeWire (needs the thread's event loop).
    pub fn connect(&self, options: &ConnectOptions) {
        match Core::connect(options) {
            Ok(core) => self.attach(Audio::new(&core)),
            Err(error) => {
                log::debug!("settings: sound: PipeWire: {error}");
                self.availability
                    .set(Availability::Unavailable(NO_PIPEWIRE.to_owned()));
            }
        }
    }

    /// Follows an audio model.
    pub fn attach(&self, audio: Audio) {
        let weak = self.this.clone();
        let subscription = audio.subscribe(move |change| {
            let Some(state) = weak.upgrade() else { return };
            if *change == AudioChange::Disconnected {
                state
                    .availability
                    .set(Availability::Unavailable(NO_PIPEWIRE.to_owned()));
            } else {
                state.availability.set(Availability::Available);
            }
            state.refresh();
        });
        *self.audio.borrow_mut() = Some(audio);
        *self.subscription.borrow_mut() = Some(subscription);
        self.availability.set(Availability::Available);
        self.refresh();
    }

    fn refresh(&self) {
        let view = self
            .audio
            .borrow()
            .as_ref()
            .map(|audio| sound_view(&audio.nodes(), &audio.defaults()));
        if let Some(view) = view {
            self.view.set(view);
            self.refresh_cards();
        }
    }

    fn with_audio(
        &self,
        what: &str,
        call: impl FnOnce(&Audio) -> Result<(), hypertk_pipewire::Error>,
    ) {
        let result = match self.audio.borrow().as_ref() {
            Some(audio) => call(audio),
            None => return,
        };
        if let Err(error) = result {
            log::warn!("settings: sound: {what}: {error}");
            self.ui
                .toast(&format!("Could not {what}: {}", describe(&error)));
        }
        self.refresh();
    }

    /// Makes the node named `name` the default output (`default.configured.audio.sink`).
    pub fn set_default_sink(&self, name: &str) {
        self.with_audio("change the output device", |audio| {
            audio.set_default_sink(name)
        });
    }

    /// Makes the node named `name` the default input.
    pub fn set_default_source(&self, name: &str) {
        self.with_audio("change the input device", |audio| {
            audio.set_default_source(name)
        });
    }

    /// Sets a node's volume (cubic, 0 to the highest the page allows).
    pub fn set_volume(&self, node: u32, volume: f64) {
        let max = self.limit.borrow().clone()();
        self.with_audio("set the volume", |audio| {
            audio.set_volume(node, volume.clamp(0.0, max) as f32)
        });
    }

    /// Sets a node's fade (front against rear).
    pub fn set_fade(&self, node: u32, fade: f64) {
        let current = self.audio.borrow().as_ref().and_then(|audio| {
            let volume = audio.node(node)?.volume?;
            Some((volume.channels, volume.channel_volumes))
        });
        let Some((channels, volumes)) = current else {
            return;
        };
        let volumes = faded(&volumes, &channels, fade);
        self.with_audio("set the fade", |audio| {
            audio.set_channel_volumes(node, &volumes)
        });
    }

    /// Sets the volume of a node's low-frequency channel.
    pub fn set_subwoofer(&self, node: u32, volume: f64) {
        let current = self.audio.borrow().as_ref().and_then(|audio| {
            let volume = audio.node(node)?.volume?;
            Some((volume.channels, volume.channel_volumes))
        });
        let Some((channels, mut volumes)) = current else {
            return;
        };
        let Some(at) = channels
            .iter()
            .position(|c| *c == AudioChannel::LowFrequency)
        else {
            return;
        };
        volumes[at] = volume.clamp(0.0, 1.0) as f32;
        self.with_audio("set the subwoofer", |audio| {
            audio.set_channel_volumes(node, &volumes)
        });
    }

    /// Mutes or unmutes a node.
    pub fn set_muted(&self, node: u32, muted: bool) {
        self.with_audio("change the mute", |audio| audio.set_muted(node, muted));
    }

    /// Sets a stereo node's balance keeping its mean volume.
    pub fn set_balance(&self, node: u32, balance: f64) {
        let channels = self.audio.borrow().as_ref().and_then(|audio| {
            let volume = audio.node(node)?.volume?;
            Some((volume.channels.clone(), volume.channel_volumes.clone()))
        });
        let Some((channels, mut volumes)) = channels else {
            return;
        };
        let left = channels.iter().position(|c| *c == AudioChannel::FrontLeft);
        let right = channels.iter().position(|c| *c == AudioChannel::FrontRight);
        let (Some(left), Some(right)) = (left, right) else {
            return;
        };
        let [new_left, new_right] = rebalanced(volumes[left], volumes[right], balance);
        volumes[left] = new_left;
        volumes[right] = new_right;
        self.with_audio("set the balance", |audio| {
            audio.set_channel_volumes(node, &volumes)
        });
    }

    /// The default output's id.
    pub fn default_sink(&self) -> Option<u32> {
        self.view.with(|view| view.default_sink)
    }

    /// The default input's id.
    pub fn default_source(&self) -> Option<u32> {
        self.view.with(|view| view.default_source)
    }
}

impl PageState for SoundState {
    fn create(page: &Rc<PageContext>) -> Rc<SoundState> {
        let state = SoundState::new(ui_of(page));
        // Over-amplification: the sliders follow GNOME's key.
        let key = page.store.value(&KeyRef::new(ALLOW_ABOVE_100));
        state.set_limit_source(move || {
            let allowed = key
                .as_ref()
                .and_then(|key| key.get().as_bool())
                .unwrap_or(false);
            if allowed { AMPLIFIED_MAX } else { 1.0 }
        });
        if page.services.event_loop().is_some() {
            state.connect(&page.services.config().pipewire);
            state.set_card_access(
                page.services.clone(),
                runner_of(page),
                CardTools::for_config(page.services.config()),
            );
        }
        state
    }
}

// ---- sound themes -----------------------------------------------------------------------------------------------

/// The sound themes installed: `(directory name, display name)` of every `<data dir>/sounds/<theme>/index.theme`, in
/// name order, one per directory name.
pub fn sound_themes(services: &Services) -> Vec<(String, String)> {
    let config = services.config();
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Some(home) = &config.data_home {
        dirs.push(home.clone());
    }
    dirs.extend(config.data_dirs.iter().cloned());
    let mut seen = BTreeSet::new();
    let mut themes = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir.join("sounds")) else {
            continue;
        };
        for entry in entries.flatten() {
            let index = entry.path().join("index.theme");
            let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !index.is_file() || !seen.insert(id.clone()) {
                continue;
            }
            let name = theme_name(&index).unwrap_or_else(|| id.clone());
            themes.push((id, name));
        }
    }
    themes.sort();
    themes
}

/// The `Name=` of a theme's `[Sound Theme]` group.
fn theme_name(index: &Path) -> Option<String> {
    let text = std::fs::read_to_string(index).ok()?;
    let mut in_group = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_group = line == "[Sound Theme]";
        } else if in_group && let Some(name) = line.strip_prefix("Name=") {
            let name = name.trim();
            return (!name.is_empty()).then(|| name.to_owned());
        }
    }
    None
}

// ---- rows -------------------------------------------------------------------------------------------------------

fn always() -> Memo<bool> {
    Prop::new(true).read_only()
}

/// The rows that need PipeWire say so while it does not answer.
fn pipewire_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    state_of::<SoundState>(page).availability.read_only()
}

/// Whether PipeWire answers (the controls' own switch: custom rows are not disabled by the row's reason).
fn connected(state: &Rc<SoundState>) -> Memo<bool> {
    let state = state.clone();
    Memo::new(move || state.availability.get() == Availability::Available)
}

fn balance_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let state = state_of::<SoundState>(page);
    Memo::new(move || {
        if let unavailable @ Availability::Unavailable(_) = state.availability.get() {
            return unavailable;
        }
        let stereo = state
            .view
            .with(|view| view.sink().is_some_and(|sink| sink.stereo));
        if stereo {
            Availability::Available
        } else {
            Availability::Unavailable("The output device is not stereo".to_owned())
        }
    })
}

/// The volume row of a direction works with a default device that has a volume.
fn device_controls_availability(page: &Rc<PageContext>, output: bool) -> Memo<Availability> {
    let state = state_of::<SoundState>(page);
    Memo::new(move || {
        if let unavailable @ Availability::Unavailable(_) = state.availability.get() {
            return unavailable;
        }
        match default_device(&state, output) {
            None => Availability::Unavailable(
                if output {
                    "There is no output device"
                } else {
                    "There is no input device"
                }
                .to_owned(),
            ),
            Some(device) if !device.has_volume => {
                Availability::Unavailable("This device has no volume control".to_owned())
            }
            Some(_) => Availability::Available,
        }
    })
}

fn output_controls_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    device_controls_availability(page, true)
}

fn input_controls_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    device_controls_availability(page, false)
}

fn theme_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let none = sound_themes(&page.services).is_empty();
    Prop::new(if none {
        Availability::Unavailable("No sound theme is installed".to_owned())
    } else {
        Availability::Available
    })
    .read_only()
}

/// A dropdown of the devices of one direction.
fn device_dropdown(page: &Rc<PageContext>, output: bool) -> Rc<dyn Control> {
    let state = state_of::<SoundState>(page);
    let kit = Kit::new(page);
    let devices = {
        let state = state.clone();
        move || {
            state.view.with(|view| {
                if output {
                    view.sinks.clone()
                } else {
                    view.sources.clone()
                }
            })
        }
    };
    let labels = {
        let devices = devices.clone();
        Memo::new(move || {
            devices()
                .iter()
                .map(|device| device.label.clone())
                .collect::<Vec<_>>()
        })
    };
    let current = {
        let (state, devices) = (state.clone(), devices.clone());
        Memo::new(move || {
            let default = if output {
                state.default_sink()
            } else {
                state.default_source()
            };
            devices()
                .iter()
                .position(|device| Some(device.id) == default)
        })
    };
    let text = {
        let (labels, current) = (labels.clone(), current.clone());
        Memo::new(move || {
            current
                .get()
                .and_then(|index| labels.get().get(index).cloned())
                .unwrap_or_default()
        })
    };
    let on_pick: Rc<dyn Fn(usize)> = {
        let state = state.clone();
        Rc::new(move |index| {
            if let Some(device) = devices().get(index) {
                if output {
                    state.set_default_sink(&device.name);
                } else {
                    state.set_default_source(&device.name);
                }
            }
        })
    };
    let item = kit.dropdown(labels, current, connected(&state), on_pick);
    ItemControl::new(item, Placement::Trailing, text)
}

fn build_output_device(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    device_dropdown(page, true)
}

fn build_input_device(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    device_dropdown(page, false)
}

/// The default device of a direction.
fn default_device(state: &SoundState, output: bool) -> Option<DeviceView> {
    state.view.with(|view| {
        if output {
            view.sink().cloned()
        } else {
            view.source().cloned()
        }
    })
}

/// The volume of the default device of a direction, up to `max` (1.0, or the over-amplification limit).
fn volume_source(
    page: &Rc<PageContext>,
    output: bool,
    max: f64,
) -> Option<crate::data::BoundValue> {
    let state = state_of::<SoundState>(page);
    let (read, writable, write) = (state.clone(), state.clone(), state);
    Some(double_source(
        if output {
            "sound/output-volume"
        } else {
            "sound/input-volume"
        },
        (0.0, max),
        move || default_device(&read, output).map_or(0.0, |device| device.volume.clamp(0.0, max)),
        move || default_device(&writable, output).is_some_and(|device| device.has_volume),
        move |volume| {
            let id = if output {
                write.default_sink()
            } else {
                write.default_source()
            };
            if let Some(id) = id {
                write.set_volume(id, volume);
            }
            Ok(())
        },
    ))
}

/// A row's control made of several: the item that holds them, its text, and the parts the layout report names.
struct Composite {
    item: Item,
    text: Memo<String>,
    parts: Vec<(&'static str, Item)>,
    /// The controls the item is made of (their handlers live as long as the row).
    _controls: Vec<Rc<dyn Control>>,
}

impl Control for Composite {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        self.parts.clone()
    }
}

/// A volume row's control: the mute button and a slider that is built again when its range changes.
struct VolumeRow {
    item: Item,
    text: Memo<String>,
    mute: Item,
    /// The slider now in the row.
    slider: Rc<RefCell<Option<Rc<dyn Control>>>>,
}

impl Control for VolumeRow {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        let mut parts = self
            .slider
            .borrow()
            .as_ref()
            .map(|slider| slider.parts())
            .unwrap_or_default();
        parts.push(("mute", self.mute.clone()));
        parts
    }
}

/// The volume row of a direction: the mute button, then the slider of 0 to 100 % (to 150 % while GNOME's
/// over-amplification key is on: the slider is built again when the key changes).
fn build_volume(page: &Rc<PageContext>, output: bool) -> Rc<dyn Control> {
    let state = state_of::<SoundState>(page);
    let kit = Kit::new(page);
    let enabled = {
        let state = state.clone();
        Memo::new(move || {
            state.availability.get() == Availability::Available
                && default_device(&state, output).is_some_and(|device| device.has_volume)
        })
    };
    let icon = {
        let state = state.clone();
        Memo::new(move || {
            let muted = default_device(&state, output).is_some_and(|device| device.muted);
            match (output, muted) {
                (true, false) => "volume_up",
                (true, true) => "volume_off",
                (false, false) => "mic",
                (false, true) => "mic_off",
            }
            .to_owned()
        })
    };
    let toggle: Rc<dyn Fn()> = {
        let state = state.clone();
        Rc::new(move || {
            let (id, muted) = (
                if output {
                    state.default_sink()
                } else {
                    state.default_source()
                },
                default_device(&state, output).is_some_and(|device| device.muted),
            );
            if let Some(id) = id {
                state.set_muted(id, !muted);
            }
        })
    };
    let mute = kit.icon_button(icon, "Mute", enabled.clone(), toggle);
    let item = Item::new();
    item.add_child(&mute);
    // The slider's place: after the button, to the row's end.
    let slot = Item::new();
    item.add_child(&slot);
    kit.parts().bind_px(&slot.implicit_height, 48.0);
    {
        let (own, other, button) = (
            item.implicit_height.clone(),
            slot.implicit_height.clone(),
            mute.height.clone(),
        );
        own.bind(move || other.get().max(button.get()));
    }
    {
        let (height, own) = (item.height.clone(), mute.height.clone());
        mute.y
            .bind(move || ((height.get() - own.get()) / 2.0).round());
    }
    {
        let button = mute.width.clone();
        slot.x.bind(move || button.get());
        let (width, button) = (item.width.clone(), mute.width.clone());
        slot.width
            .bind(move || (width.get() - button.get()).max(0.0));
        let height = item.height.clone();
        slot.height.bind(move || height.get());
    }
    let current: Rc<RefCell<Option<Rc<dyn Control>>>> = Rc::new(RefCell::new(None));
    let revision = Prop::new(0u64);
    {
        let (state, page, slot, current, revision, enabled) = (
            state.clone(),
            Rc::downgrade(page),
            slot.clone(),
            current.clone(),
            revision.clone(),
            enabled.clone(),
        );
        slot.clone().scope().effect(move || {
            let max = state.max_volume();
            let Some(page) = page.upgrade() else { return };
            hypertk::untracked(|| {
                let value = volume_source(&page, output, max).expect("the volume source");
                let slider = build(
                    &ControlKind::slider(0.0, max, 0.01, Unit::Fraction),
                    &ControlContext {
                        value,
                        label: "Volume".to_owned(),
                        enabled: enabled.clone(),
                        page: page.clone(),
                    },
                );
                for old in slot.children() {
                    old.destroy();
                }
                slot.add_child(slider.item());
                {
                    let width = slot.width.clone();
                    slider.item().width.bind(move || width.get());
                }
                {
                    let (height, own, item) = (
                        slot.height.clone(),
                        slider.item().height.clone(),
                        slider.item().clone(),
                    );
                    item.y
                        .bind(move || ((height.get() - own.get()) / 2.0).round());
                }
                *current.borrow_mut() = Some(slider);
                revision.update(|revision| *revision += 1);
            });
        });
    }
    let text = {
        let (current, revision) = (current.clone(), revision.clone());
        Memo::new(move || {
            revision.get();
            current
                .borrow()
                .as_ref()
                .map(|slider| slider.value_text().get())
                .unwrap_or_default()
        })
    };
    Rc::new(VolumeRow {
        item,
        text,
        mute,
        slider: current,
    })
}

fn build_output_volume(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    build_volume(page, true)
}

fn build_input_volume(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    build_volume(page, false)
}

/// A balance in words: "Center", "Left 40 %", "Right 25 %".
pub fn balance_text(balance: f64) -> String {
    let percent = (balance.abs() * 100.0).round();
    if percent < 1.0 {
        "Center".to_owned()
    } else if balance < 0.0 {
        format!("Left {percent} %")
    } else {
        format!("Right {percent} %")
    }
}

fn balance_source(page: &Rc<PageContext>) -> Option<crate::data::BoundValue> {
    let state = state_of::<SoundState>(page);
    let (read, writable, write) = (state.clone(), state.clone(), state);
    Some(double_source(
        "sound/balance",
        (-1.0, 1.0),
        move || {
            read.view
                .with(|view| view.sink().map_or(0.0, |sink| sink.balance))
        },
        move || {
            writable
                .view
                .with(|view| view.sink().is_some_and(|sink| sink.stereo))
        },
        move |balance| {
            if let Some(id) = write.default_sink() {
                write.set_balance(id, balance);
            }
            Ok(())
        },
    ))
}

/// A slider from -1 to 1 whose value is told in words (the slider's own number is hidden): the balance and the fade.
fn words_slider(
    page: &Rc<PageContext>,
    value: crate::data::BoundValue,
    label: &str,
    enabled: Memo<bool>,
    words: Memo<String>,
) -> Rc<dyn Control> {
    let slider = build(
        &ControlKind::slider(-1.0, 1.0, 0.05, Unit::None),
        &ControlContext {
            value,
            label: label.to_owned(),
            enabled,
            page: page.clone(),
        },
    );
    // The slider's last child is its number label: it gives way to the words, in the same place.
    if let Some(number) = slider.item().children().last() {
        number.visible.set(false);
    }
    let text = Kit::new(page).text(words.clone(), TextRole::Hint, false);
    slider.item().add_child(&text);
    {
        let (width, own) = (slider.item().width.clone(), text.width.clone());
        text.width.set(NUMBER_LABEL_WIDTH);
        text.x.bind(move || width.get() - own.get());
    }
    {
        let (height, own) = (slider.item().height.clone(), text.height.clone());
        text.y
            .bind(move || ((height.get() - own.get()) / 2.0).round());
    }
    let item = slider.item().clone();
    let parts = slider.parts();
    Rc::new(Composite {
        item,
        text: words,
        parts,
        _controls: vec![slider],
    })
}

/// The balance row: a slider from left to right whose value is told in words.
fn build_balance(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<SoundState>(page);
    let enabled = {
        let state = state.clone();
        Memo::new(move || {
            state.availability.get() == Availability::Available
                && state
                    .view
                    .with(|view| view.sink().is_some_and(|sink| sink.stereo))
        })
    };
    let words = {
        let state = state.clone();
        Memo::new(move || {
            balance_text(
                state
                    .view
                    .with(|view| view.sink().map_or(0.0, |sink| sink.balance)),
            )
        })
    };
    let value = balance_source(page).expect("the balance source");
    words_slider(page, value, "Balance", enabled, words)
}

fn fade_source(page: &Rc<PageContext>) -> crate::data::BoundValue {
    let state = state_of::<SoundState>(page);
    let (read, writable, write) = (state.clone(), state.clone(), state);
    double_source(
        "sound/fade",
        (-1.0, 1.0),
        move || {
            read.view
                .with(|view| view.sink().and_then(|sink| sink.fade).unwrap_or(0.0))
        },
        move || {
            writable
                .view
                .with(|view| view.sink().is_some_and(|sink| sink.fade.is_some()))
        },
        move |fade| {
            if let Some(id) = write.default_sink() {
                write.set_fade(id, fade);
            }
            Ok(())
        },
    )
}

/// The fade row: front against rear, told in words.
fn build_fade(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<SoundState>(page);
    let enabled = {
        let state = state.clone();
        Memo::new(move || {
            state.availability.get() == Availability::Available
                && state
                    .view
                    .with(|view| view.sink().is_some_and(|sink| sink.fade.is_some()))
        })
    };
    let words = {
        let state = state.clone();
        Memo::new(move || {
            fade_text(
                state
                    .view
                    .with(|view| view.sink().and_then(|sink| sink.fade).unwrap_or(0.0)),
            )
        })
    };
    words_slider(page, fade_source(page), "Fade", enabled, words)
}

fn fade_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let state = state_of::<SoundState>(page);
    Memo::new(move || {
        if let unavailable @ Availability::Unavailable(_) = state.availability.get() {
            return unavailable;
        }
        let has = state
            .view
            .with(|view| view.sink().is_some_and(|sink| sink.fade.is_some()));
        if has {
            Availability::Available
        } else {
            Availability::Unavailable("The output device has no rear speakers".to_owned())
        }
    })
}

fn subwoofer_source(page: &Rc<PageContext>) -> crate::data::BoundValue {
    let state = state_of::<SoundState>(page);
    let (read, writable, write) = (state.clone(), state.clone(), state);
    double_source(
        "sound/subwoofer",
        (0.0, 1.0),
        move || {
            read.view.with(|view| {
                view.sink()
                    .and_then(|sink| sink.subwoofer)
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0)
            })
        },
        move || {
            writable
                .view
                .with(|view| view.sink().is_some_and(|sink| sink.subwoofer.is_some()))
        },
        move |volume| {
            if let Some(id) = write.default_sink() {
                write.set_subwoofer(id, volume);
            }
            Ok(())
        },
    )
}

/// The subwoofer row: the low-frequency channel's volume.
fn build_subwoofer(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<SoundState>(page);
    let enabled = {
        let state = state.clone();
        Memo::new(move || {
            state.availability.get() == Availability::Available
                && state
                    .view
                    .with(|view| view.sink().is_some_and(|sink| sink.subwoofer.is_some()))
        })
    };
    build(
        &ControlKind::slider(0.0, 1.0, 0.01, Unit::Fraction),
        &ControlContext {
            value: subwoofer_source(page),
            label: "Subwoofer".to_owned(),
            enabled,
            page: page.clone(),
        },
    )
}

fn subwoofer_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let state = state_of::<SoundState>(page);
    Memo::new(move || {
        if let unavailable @ Availability::Unavailable(_) = state.availability.get() {
            return unavailable;
        }
        let has = state
            .view
            .with(|view| view.sink().is_some_and(|sink| sink.subwoofer.is_some()));
        if has {
            Availability::Available
        } else {
            Availability::Unavailable("The output device has no subwoofer channel".to_owned())
        }
    })
}

/// A dropdown of the profiles of the default device's card ("Configuration").
fn profile_dropdown(page: &Rc<PageContext>, output: bool) -> Rc<dyn Control> {
    let state = state_of::<SoundState>(page);
    let kit = Kit::new(page);
    let card = {
        let state = state.clone();
        move || {
            state.cards.with(|cards| {
                if output {
                    cards.output.clone()
                } else {
                    cards.input.clone()
                }
            })
        }
    };
    let labels = {
        let card = card.clone();
        Memo::new(move || {
            card()
                .map(|card| {
                    card.choices()
                        .iter()
                        .map(|profile| profile.description.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };
    let current = {
        let card = card.clone();
        Memo::new(move || card().and_then(|card| card.current_choice()))
    };
    let text = {
        let (labels, current) = (labels.clone(), current.clone());
        Memo::new(move || {
            current
                .get()
                .and_then(|index| labels.get().get(index).cloned())
                .unwrap_or_default()
        })
    };
    let on_pick: Rc<dyn Fn(usize)> = {
        let (state, card) = (state.clone(), card.clone());
        Rc::new(move |index| {
            let Some(card) = card() else { return };
            if let Some(profile) = card.choices().get(index) {
                state.set_card_profile(card.id, profile.index);
            }
        })
    };
    let item = kit.dropdown(labels, current, connected(&state), on_pick);
    ItemControl::new(item, Placement::Trailing, text)
}

fn build_output_profile(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    profile_dropdown(page, true)
}

fn build_input_profile(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    profile_dropdown(page, false)
}

/// The profile row works while the default device has a card with profiles.
fn profile_availability(page: &Rc<PageContext>, output: bool) -> Memo<Availability> {
    let state = state_of::<SoundState>(page);
    Memo::new(move || {
        if let unavailable @ Availability::Unavailable(_) = state.availability.get() {
            return unavailable;
        }
        let has = state.cards.with(|cards| {
            if output {
                cards.output.is_some()
            } else {
                cards.input.is_some()
            }
        });
        if has {
            Availability::Available
        } else {
            Availability::Unavailable(
                if output {
                    "The output device has no card profiles"
                } else {
                    "The input device has no card profiles"
                }
                .to_owned(),
            )
        }
    })
}

fn output_profile_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    profile_availability(page, true)
}

fn input_profile_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    profile_availability(page, false)
}

/// The width of a slider's value label (the slider keeps this much room at its end).
const NUMBER_LABEL_WIDTH: f32 = 64.0;

/// The rows of the playback streams; `max` is the highest volume the sliders reach (1.0 or the over-amplification
/// limit).
pub fn stream_rows(view: &SoundView, max: f64) -> Vec<RowData> {
    if view.streams.is_empty() {
        return vec![
            RowData::new("none", "No application is playing sound", "")
                .icon("volume_off")
                .enabled(false),
        ];
    }
    view.streams
        .iter()
        .map(|stream| {
            RowData::new(
                stream.id.to_string(),
                stream.app.clone(),
                if stream.media.is_empty() {
                    String::new()
                } else {
                    stream.media.clone()
                },
            )
            .icon(stream.icon)
            .trail(Trail::Slider {
                id: "volume",
                percent: (stream.volume.clamp(0.0, max) * 100.0).round(),
                max: (max * 100.0).round(),
                enabled: !stream.muted && stream.has_volume,
            })
            .trail(Trail::Icon {
                id: "mute",
                icon: if stream.muted {
                    "volume_off"
                } else {
                    "volume_up"
                },
                name: "Mute",
                enabled: stream.has_volume,
            })
        })
        .collect()
}

fn build_streams(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<SoundState>(page);
    let rows = {
        let state = state.clone();
        Memo::new(move || {
            let max = state.max_volume();
            state.view.with(|view| stream_rows(view, max))
        })
    };
    let act: ActHandler = {
        let state = state.clone();
        Rc::new(move |key, act| {
            let Ok(id) = key.parse::<u32>() else { return };
            match act {
                Act::Slide("volume", percent) => state.set_volume(id, percent / 100.0),
                Act::Button("mute") => {
                    let muted = state
                        .view
                        .with(|view| view.streams.iter().find(|s| s.id == id).map(|s| s.muted));
                    if let Some(muted) = muted {
                        state.set_muted(id, !muted);
                    }
                }
                _ => {}
            }
        })
    };
    let item = RowList::build(&Kit::new(page), rows, act);
    ItemControl::list(page, item)
}

fn build_theme(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let kit = Kit::new(page);
    let themes = sound_themes(&page.services);
    let key = page.store.value(&KeyRef::new(THEME_NAME));
    let labels = Prop::new(
        themes
            .iter()
            .map(|(_, name)| name.clone())
            .collect::<Vec<_>>(),
    )
    .read_only();
    let current = {
        let (themes, key) = (themes.clone(), key.clone());
        Memo::new(move || {
            let value = key.as_ref().map(|key| key.get())?;
            let id = value.as_str()?.to_owned();
            themes.iter().position(|(theme, _)| *theme == id)
        })
    };
    let text = {
        let (labels, current) = (labels.clone(), current.clone());
        Memo::new(move || {
            current
                .get()
                .and_then(|index| labels.get().get(index).cloned())
                .unwrap_or_default()
        })
    };
    let toast = ui_of(page);
    let on_pick: Rc<dyn Fn(usize)> = Rc::new(move |index| {
        let (Some(key), Some((id, _))) = (&key, themes.get(index)) else {
            return;
        };
        if let Err(error) = key.set(Variant::String(id.clone())) {
            toast.toast(&error.to_string());
        }
    });
    ItemControl::new(
        kit.dropdown(labels, current, always(), on_pick),
        Placement::Trailing,
        text,
    )
}

/// The Sound page (docs/SETTINGS.md section 5.4).
pub fn page() -> PageSpec {
    PageSpec::new("sound", "sound", "Sound", "volume_up")
        .hint("Output, input, alerts")
        .keywords(&[
            "audio",
            "speaker",
            "speakers",
            "headphones",
            "microphone",
            "volume",
            "mute",
            "balance",
            "pipewire",
            "alert",
            "sound theme",
            "event sounds",
        ])
        .section(SectionSpec::new(
            "Output",
            vec![
                RowSpec::custom(
                    "sound/output-device",
                    "Output device",
                    &[],
                    build_output_device,
                )
                .icon("speaker")
                .keywords(&["speakers", "default output"])
                .available(pipewire_availability),
                RowSpec::custom(
                    "sound/output-profile",
                    "Configuration",
                    &[],
                    build_output_profile,
                )
                .icon("settings_input_component")
                .summary("The output device's card profile")
                .keywords(&[
                    "profile", "card", "surround", "stereo", "digital", "hdmi", "a2dp", "headset",
                ])
                .available(output_profile_availability),
                RowSpec::custom("sound/output-volume", "Volume", &[], build_output_volume)
                    .keywords(&["mute", "loudness"])
                    .available(output_controls_availability),
                RowSpec::key(ALLOW_ABOVE_100, "Over-amplification")
                    .icon("graphic_eq")
                    .summary("Allow volumes up to 150 %, louder than the device's normal maximum"),
                RowSpec::custom("sound/balance", "Balance", &[], build_balance)
                    .icon("balance")
                    .summary("Left to right")
                    .available(balance_availability),
                RowSpec::custom("sound/fade", "Fade", &[], build_fade)
                    .icon("swap_vert")
                    .summary("Front to rear")
                    .keywords(&["rear", "surround"])
                    .available(fade_availability),
                RowSpec::custom("sound/subwoofer", "Subwoofer", &[], build_subwoofer)
                    .icon("speaker")
                    .keywords(&["bass", "lfe", "low frequency"])
                    .available(subwoofer_availability),
            ],
        ))
        .section(SectionSpec::new(
            "Input",
            vec![
                RowSpec::custom(
                    "sound/input-device",
                    "Input device",
                    &[],
                    build_input_device,
                )
                .icon("mic")
                .keywords(&["microphone", "default input"])
                .available(pipewire_availability),
                RowSpec::custom(
                    "sound/input-profile",
                    "Configuration",
                    &[],
                    build_input_profile,
                )
                .icon("settings_input_component")
                .summary("The input device's card profile")
                .keywords(&["profile", "card", "headset"])
                .available(input_profile_availability),
                RowSpec::custom("sound/input-volume", "Volume", &[], build_input_volume)
                    .keywords(&["mute", "microphone"])
                    .available(input_controls_availability),
            ],
        ))
        .section(SectionSpec::new(
            "Volume levels",
            vec![
                RowSpec::custom("sound/streams", "", &[], build_streams)
                    .available(pipewire_availability),
            ],
        ))
        .section(SectionSpec::new(
            "Alert sounds",
            vec![
                RowSpec::key(EVENT_SOUNDS, "Event sounds")
                    .icon("notifications_active")
                    .summary("Applications that play sounds through the sound theme"),
                RowSpec::custom("sound/theme", "Sound theme", &[THEME_NAME], build_theme)
                    .icon("library_music")
                    .available(theme_availability),
                RowSpec::key(INPUT_FEEDBACK, "Input feedback sounds").icon("touch_app"),
            ],
        ))
}

#[cfg(test)]
mod tests;
