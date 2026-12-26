// Ported from hyper-shell (Apache-2.0):
//   Core/HyprlandDecoration.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the options are read with Hyprland's IPC (`j/getoption <name>`, the same JSON as `hyprctl -j getoption`)
// unless HYPER_SHELL_HYPRCTL names a stand-in program, which is run as the QML runs hyprctl; the reload comes as
// `Event::ConfigReloaded` from the adapter's raw events.
//
// PORT: the QML's `cutoutRadius` property went with the owner's newest changes: `ScreenProfile::decoration_radius`
// computes it per screen, with that screen's gaps.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::hyprland_decoration as decoration;
use hypertk::core::EventLoop;
use hypertk::{Prop, Subscription};
use hypertk_svc_hyprland::Event;

use crate::services::hyprland::{HyprlandState, run_stand_in};

/// The options read, in order: `decoration:rounding`, `general:border_size`, `general:gaps_out`.
pub const OPTIONS: [&str; 3] = [
    "decoration:rounding",
    "general:border_size",
    "general:gaps_out",
];

/// The windows' corner rounding, borders and outer gaps in Hyprland's configuration (`decoration:rounding`,
/// `general:border_size`, `general:gaps_out`), read at the start and after every reload of the configuration. The
/// frame rounds its cutout to match the windows' corners (`ScreenProfile::frame_radius`, with the screen's own gaps:
/// none on a phone-sized screen); outside Hyprland, or while nothing is read, the values stay -1 and the frame keeps
/// its own rounding.
pub struct HyprlandDecoration {
    /// `inHyprland`: `HYPRLAND_INSTANCE_SIGNATURE` is set.
    pub in_hyprland: bool,
    /// `rounding`, logical px, -1 while unknown (`Decoration.integer` of the reply).
    pub rounding: Prop<f64>,
    /// `borderSize`, -1 while unknown.
    pub border_size: Prop<f64>,
    /// `gapsOut`, -1 while unknown (`Decoration.gapsOut` of the reply).
    pub gaps_out: Prop<f64>,
    /// The three readers, in the order of [`OPTIONS`].
    readers: [Reader; 3],
    hyprland: Rc<HyprlandState>,
    hyprctl: Option<String>,
    event_loop: Option<EventLoop>,
    this: Weak<HyprlandDecoration>,
    _reload: Subscription,
}

/// A reader of one option (the QML's `Reader`): asked again while it runs, it reads once more when it is done.
#[derive(Default)]
struct Reader {
    running: Cell<bool>,
    again: Cell<bool>,
}

/// A QML `int` property's value of a JS number: truncated (-1 stays -1).
fn int_property(value: f64) -> f64 {
    if value.is_finite() {
        value.trunc()
    } else {
        0.0
    }
}

impl HyprlandDecoration {
    /// Reads at once (`Component.onCompleted: read()`) and again on every `configreloaded`. A read asked for while
    /// one of the same option runs reads once more when it is done (the `Reader`'s `again`).
    pub fn new(
        in_hyprland: bool,
        hyprland: &Rc<HyprlandState>,
        hyprctl: Option<String>,
        event_loop: Option<&EventLoop>,
    ) -> Rc<HyprlandDecoration> {
        let rounding = Prop::new(-1.0);
        let border_size = Prop::new(-1.0);
        let gaps_out = Prop::new(-1.0);
        let this = Rc::new_cyclic(|weak: &Weak<HyprlandDecoration>| {
            // Connections { target: Hyprland; onRawEvent: configreloaded → read() }
            let reload = {
                let weak = weak.clone();
                hyprland.raw_event.connect(move |event| {
                    if matches!(event, Event::ConfigReloaded)
                        && let Some(decoration) = weak.upgrade()
                    {
                        decoration.read();
                    }
                })
            };
            HyprlandDecoration {
                in_hyprland,
                rounding,
                border_size,
                gaps_out,
                readers: Default::default(),
                hyprland: hyprland.clone(),
                hyprctl,
                event_loop: event_loop.cloned(),
                this: weak.clone(),
                _reload: reload,
            }
        });
        // Component.onCompleted: read()
        this.read();
        this
    }

    /// `read()`: nothing outside Hyprland; else the three options.
    pub fn read(&self) {
        if !self.in_hyprland {
            return;
        }
        for index in 0..OPTIONS.len() {
            self.start(index);
        }
    }

    /// `Reader.start()`.
    fn start(&self, index: usize) {
        let reader = &self.readers[index];
        if reader.running.get() {
            reader.again.set(true);
        } else {
            self.run(index);
        }
    }

    /// `running = true`, and on exit the value and the read once more when asked again meanwhile.
    fn run(&self, index: usize) {
        self.readers[index].running.set(true);
        let weak = self.this.clone();
        let done = move |reply: std::io::Result<String>| {
            let Some(this) = weak.upgrade() else {
                return;
            };
            // StdioCollector's text is empty when hyprctl gave nothing: the parsers make -1 of it.
            let text = reply.unwrap_or_default();
            match index {
                0 => this.rounding.set(int_property(decoration::integer(&text))),
                1 => this
                    .border_size
                    .set(int_property(decoration::integer(&text))),
                _ => this.gaps_out.set(int_property(decoration::gaps_out(&text))),
            }
            let reader = &this.readers[index];
            reader.running.set(false);
            if reader.again.replace(false) {
                this.run(index);
            }
        };
        let option = OPTIONS[index];
        match &self.hyprctl {
            Some(program) => run_stand_in(
                self.event_loop.as_ref(),
                program,
                &["-j", "getoption", option],
                done,
            ),
            None => self
                .hyprland
                .request(&format!("j/getoption {option}"), done),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use hypertk_svc_hyprland::Event;

    use super::*;
    use crate::services::hyprland::HyprlandState;

    /// Hyprland 0.57.2's `j/getoption` replies (src/ipc/s1/Commands.cpp dispatchGetOption).
    fn reply(command: &str) -> String {
        match command {
            "j/getoption decoration:rounding" => {
                r#"{"option": "decoration:rounding", "int": 10, "set": true }"#.to_owned()
            }
            "j/getoption general:border_size" => {
                r#"{"option": "general:border_size", "int": 2, "set": false }"#.to_owned()
            }
            "j/getoption general:gaps_out" => {
                r#"{"option": "general:gaps_out", "css": "20 12 20 12", "set": true }"#.to_owned()
            }
            other => panic!("unexpected request {other}"),
        }
    }

    fn answer_all(hyprland: &HyprlandState) -> Vec<String> {
        let requests = hyprland.take_requests();
        let commands = requests
            .iter()
            .map(|request| request.command.clone())
            .collect();
        for request in requests {
            let text = reply(&request.command);
            request.answer(Ok(text));
        }
        commands
    }

    #[test]
    fn the_options_are_read_at_the_start() {
        let hyprland = HyprlandState::headless();
        let decoration = HyprlandDecoration::new(true, &hyprland, None, None);
        assert_unknown(&decoration);
        assert_eq!(
            answer_all(&hyprland),
            [
                "j/getoption decoration:rounding",
                "j/getoption general:border_size",
                "j/getoption general:gaps_out"
            ]
        );
        assert_eq!(decoration.rounding.get(), 10.0);
        assert_eq!(decoration.border_size.get(), 2.0);
        // The smallest of the CSS gaps.
        assert_eq!(decoration.gaps_out.get(), 12.0);
    }

    /// Outside Hyprland, or while hyprctl gives nothing, the three values stay -1.
    fn assert_unknown(decoration: &HyprlandDecoration) {
        assert_eq!(decoration.rounding.get(), -1.0);
        assert_eq!(decoration.border_size.get(), -1.0);
        assert_eq!(decoration.gaps_out.get(), -1.0);
    }

    #[test]
    fn a_reload_reads_again_and_a_read_during_a_read_reads_once_more() {
        let hyprland = HyprlandState::headless();
        let decoration = HyprlandDecoration::new(true, &hyprland, None, None);
        answer_all(&hyprland);
        hyprland.raw_event.emit(Event::ConfigReloaded);
        let first = hyprland.take_requests();
        assert_eq!(first.len(), 3);
        // Asked again while the three run: each reads once more when it is done, not at once.
        decoration.read();
        decoration.read();
        assert!(hyprland.take_requests().is_empty());
        for request in first {
            request.answer(Ok(r#"{"option": "x", "int": 4, "set": true }"#.to_owned()));
        }
        assert_eq!(decoration.rounding.get(), 4.0);
        assert_eq!(answer_all(&hyprland).len(), 3, "one more read each");
        assert!(hyprland.take_requests().is_empty());
        assert_eq!(decoration.rounding.get(), 10.0);
        assert_eq!(decoration.border_size.get(), 2.0);
        assert_eq!(decoration.gaps_out.get(), 12.0);
        // A reply that cannot be read: -1.
        hyprland.raw_event.emit(Event::ConfigReloaded);
        for request in hyprland.take_requests() {
            request.answer(Ok("no such option".to_owned()));
        }
        assert_unknown(&decoration);
        // Other events read nothing.
        hyprland.raw_event.emit(Event::Unknown {
            name: "bottomswipe".into(),
            data: String::new(),
        });
        assert!(hyprland.take_requests().is_empty());
    }

    #[test]
    fn outside_hyprland_nothing_is_read() {
        let hyprland = HyprlandState::headless();
        let decoration = HyprlandDecoration::new(false, &hyprland, None, None);
        decoration.read();
        hyprland.raw_event.emit(Event::ConfigReloaded);
        assert!(hyprland.take_requests().is_empty());
        assert_unknown(&decoration);
        assert!(!decoration.in_hyprland);
        let _ = Rc::clone(&decoration);
    }
}
