// hyper-shell, no QML counterpart: what the quick settings tests of p2-quick-settings share: a headless shell, a model
// over a registry of stand-in tiles (each catalogue key with a label, Internet, Wi-Fi and Bluetooth with TileDetails'
// marker, Printers an action tile with details), a fake edit host, the thread's event loop and bounded runs of it.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use hyper_shell_logic::shade::shade_layout::{self, Dimensions};
use hypertk::Memo;
use hypertk::core::EventLoop;

use crate::context::{DevHooks, HeadlessOptions, Shell, ShellContext};
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::shade::brightness::Brightness;
use crate::shade::qs_edit_state::{EditHit, EditHost};
use crate::shade::quick_settings_model::QuickSettingsModel;
use crate::shade::tiles::qs_tile_def::{QsTileDef, marker_details};
use crate::shade::tiles::tile_registry::TileRegistry;

/// A headless shell with one screen, settings ready.
pub(crate) fn shell() -> Shell {
    shell_with(DevHooks::default())
}

/// A headless shell with these hooks.
pub(crate) fn shell_with(hooks: DevHooks) -> Shell {
    ShellContext::headless(HeadlessOptions {
        settings_ready: true,
        hooks,
        screen_names: vec!["HEADLESS-1".to_owned()],
        ..HeadlessOptions::default()
    })
}

/// A 1280 x 720 screen at scale 1.
pub(crate) fn profile(shell: &Shell) -> Rc<ScreenProfile> {
    ScreenProfile::new(shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0))
}

/// The phone sizes (`shadeLayout.dimensions(false)`).
pub(crate) fn dims() -> Memo<Dimensions> {
    Memo::new(|| shade_layout::dimensions(false))
}

/// The label of a stand-in tile.
pub(crate) fn label_of(key: &str) -> &'static str {
    match key {
        "internet" => "Internet",
        "wifi" => "Wi-Fi",
        "bt" => "Bluetooth",
        "airplane" => "Airplane mode",
        "hotspot" => "Hotspot",
        "vpn" => "VPN",
        "tailscale" => "Tailscale",
        "dnd" => "Do Not Disturb",
        "battery" => "Battery Saver",
        "flashlight" => "Flashlight",
        "screenrecord" => "Screen record",
        "screenshot" => "Screenshot",
        "colorpicker" => "Color picker",
        "printers" => "Printers",
        "diskusage" => "Disk usage",
        "audio_output" => "Audio output",
        "audio_input" => "Audio input",
        "dark" => "Dark theme",
        "night" => "Night Light",
        "rotation" => "Auto-rotate",
        "inversion" => "Color inversion",
        "color_correction" => "Color correction",
        "reduce_brightness" => "Extra dim",
        "keep_awake" => "Keep awake",
        "mictoggle" => "Microphone access",
        _ => "Tile",
    }
}

/// A stand-in tile: its label, an icon named after the key, a toggle that flips `active`.
pub(crate) fn stand_in(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    def.label.set(label_of(key).to_owned());
    def.icon.set(format!("icon_{key}"));
    match key {
        "internet" | "wifi" | "bt" => def.set_details(marker_details()),
        "printers" => {
            def.toggles.set(false);
            def.set_details(marker_details());
        }
        _ => {}
    }
    let active = def.active.clone();
    def.set_toggle(move || active.set(!active.get_untracked()));
    def
}

/// A registry of stand-in tiles for every catalogue key.
pub(crate) fn registry(shell: &Shell) -> Rc<TileRegistry> {
    TileRegistry::with_loader(shell, |_entry| Ok(stand_in))
}

/// The model over stand-in tiles.
pub(crate) fn model(shell: &Shell) -> Rc<QuickSettingsModel> {
    QuickSettingsModel::with_parts(shell, registry(shell), Brightness::new(shell))
}

/// An edit host answering from a function, recording `drag_at`.
pub(crate) struct FakeHost {
    pub locate: Box<dyn Fn(f64, f64) -> EditHit>,
    pub drags: RefCell<Vec<(f64, f64, i32)>>,
}

impl FakeHost {
    pub(crate) fn new(locate: impl Fn(f64, f64) -> EditHit + 'static) -> Rc<FakeHost> {
        Rc::new(FakeHost {
            locate: Box::new(locate),
            drags: RefCell::new(Vec::new()),
        })
    }
}

impl EditHost for FakeHost {
    fn locate(&self, x: f64, y: f64) -> EditHit {
        (self.locate)(x, y)
    }

    fn drag_at(&self, x: f64, y: f64, edge: i32) {
        self.drags.borrow_mut().push((x, y, edge));
    }

    fn slop(&self) -> f64 {
        8.0
    }
}

/// The thread's event loop (made when the thread has none).
pub(crate) fn event_loop() -> EventLoop {
    EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
}

/// Runs the loop for `duration`.
pub(crate) fn run_for(event_loop: &EventLoop, duration: Duration) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        event_loop
            .dispatch(Some(Duration::from_millis(5)))
            .expect("the loop dispatches");
    }
}

/// The keys of a layout list, `key:L` for a large tile.
pub(crate) fn keys(list: &[hyper_shell_logic::shade::tiles::tile_catalog::TileSpec]) -> String {
    use hyper_shell_logic::shade::tiles::tile_catalog::TileSize;
    list.iter()
        .map(|tile| {
            if tile.size == TileSize::Large {
                format!("{}:L", tile.key)
            } else {
                tile.key.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
