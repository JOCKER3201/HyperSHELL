// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/NightLightTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's NightDisplayTile: Night Light on or off, its secondary label by the schedule as getSecondaryLabel() makes
// it ("Until %1" / "On at %1" with custom times, none without a schedule). The light is a master switch here (DMS's
// night mode): while on with a schedule it is amber inside the night only, so the label tells which part of the
// schedule is now; while off nothing is scheduled. Backed by Core/NightLight; not offered without gamma (or CTM)
// control. Gamma acts only on the compositor the shell runs in (localEffect).
//
// PORT: `toLocaleTimeString(Qt.locale(), Locale.ShortFormat)` is `short_time`: Qt's short time of the locale the
// process runs in (`LC_ALL`, else `LC_TIME`, else `LANG`, as the panel's clock reads it), for the locales docs/SHELL.md
// section 13 lists, as Qt 6.12.1 prints them (observed with `qml`, offscreen: `new Date(2000, 0, 1, h, m)
// .toLocaleTimeString(Qt.locale(name), Locale.ShortFormat)` for 22:00, 06:05, 00:30 and 12:00); any other locale gets
// `HH:mm`, as the panel's clock does.
//
// Owner: p2-tiles-display.

use std::rc::Rc;

use hyper_shell_logic::core::night_light::{self as night, SecondaryKind};

use crate::context::Shell;
use crate::shade::tiles::night_light_details;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The NightLight tile: its `QsTileDef`, bound as NightLightTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let light = shell.night_light();
    // `kind`.
    let kind = {
        let light = light.clone();
        hypertk::Memo::new(move || {
            if light.enabled.get() {
                night::secondary_kind(&light.schedule.get(), light.night.get())
            } else {
                SecondaryKind::None
            }
        })
    };
    def.label.set("Night Light".to_owned());
    {
        let light = light.clone();
        def.secondary.bind(move || {
            let toggle_time = |on: bool| {
                let settings = light.settings.get();
                night::toggle_time(&light.schedule.get(), on, &settings.start, &settings.end)
            };
            match kind.get() {
                SecondaryKind::Until => format!("Until {}", time_label(&toggle_time(true))),
                SecondaryKind::OnAt => format!("On at {}", time_label(&toggle_time(false))),
                SecondaryKind::None => String::new(),
            }
        });
    }
    def.icon.set("nightlight".to_owned());
    {
        let light = light.clone();
        def.active.bind(move || light.enabled.get());
    }
    {
        let light = light.clone();
        def.shown.bind(move || light.available.get());
    }
    def.local_effect.set(true);
    def.set_details(night_light_details::factory());
    def.set_toggle(move || light.toggle());
    def
}

/// `timeLabel(time)`: "HH:MM" as the locale's short time (`Locale.ShortFormat`), the text itself when it is not a time.
pub fn time_label(time: &str) -> String {
    time_label_in(&locale_from_env(), time)
}

/// [`time_label`] in a given locale (`pl_PL.UTF-8`, `C`, "" for none).
pub(crate) fn time_label_in(locale: &str, time: &str) -> String {
    match night::time_parts(time) {
        Some(parts) => short_time(locale, parts.hours, parts.minutes),
        None => time.to_owned(),
    }
}

/// The locale the shell's texts follow: `LC_ALL`, else `LC_TIME`, else `LANG` (empty values count as unset).
pub(crate) fn locale_from_env() -> String {
    ["LC_ALL", "LC_TIME", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
        .unwrap_or_default()
}

/// How a locale writes a short time.
enum ShortFormat {
    /// `HH:mm` (padded) or `H:mm`.
    Hours24 { padded: bool },
    /// `h:mm` with the day period after (`h:mm\u{202f}Ap`, `h:mm Ap`) or before (`Ap h:mm`, `Aph:mm`).
    Hours12 {
        am: &'static str,
        pm: &'static str,
        separator: &'static str,
        period_first: bool,
        arabic_digits: bool,
    },
}

/// Qt 6.12.1's short time formats of the locales docs/SHELL.md section 13 lists (observed).
fn short_format(locale: &str) -> ShortFormat {
    // The name before the codeset and the modifier (`pl_PL.UTF-8`, `sr_RS@latin`).
    let name = locale.split(['.', '@']).next().unwrap_or_default();
    let twelve = |am, pm, separator, period_first| ShortFormat::Hours12 {
        am,
        pm,
        separator,
        period_first,
        arabic_digits: false,
    };
    match name {
        "ja_JP" => ShortFormat::Hours24 { padded: false },
        "en_US" => twelve("AM", "PM", "\u{202f}", false),
        "en_CA" | "es_US" => twelve("a.m.", "p.m.", "\u{202f}", false),
        "en_AU" => twelve("am", "pm", "\u{202f}", false),
        "ko_KR" => twelve("오전", "오후", " ", true),
        "zh_TW" => twelve("上午", "下午", "", true),
        "hi_IN" => twelve("am", "pm", " ", false),
        "ar_EG" => ShortFormat::Hours12 {
            am: "ص",
            pm: "م",
            separator: " ",
            period_first: false,
            arabic_digits: true,
        },
        // C, POSIX, unset, en_GB, de_DE, fr_FR, pl_PL, zh_CN and every other locale.
        _ => ShortFormat::Hours24 { padded: true },
    }
}

/// `new Date(2000, 0, 1, hours, minutes).toLocaleTimeString(Qt.locale(), Locale.ShortFormat)` in `locale`.
pub(crate) fn short_time(locale: &str, hours: u32, minutes: u32) -> String {
    match short_format(locale) {
        ShortFormat::Hours24 { padded: true } => format!("{hours:02}:{minutes:02}"),
        ShortFormat::Hours24 { padded: false } => format!("{hours}:{minutes:02}"),
        ShortFormat::Hours12 {
            am,
            pm,
            separator,
            period_first,
            arabic_digits,
        } => {
            let hour = match hours % 12 {
                0 => 12,
                hour => hour,
            };
            let mut clock = format!("{hour}:{minutes:02}");
            if arabic_digits {
                clock = clock
                    .chars()
                    .map(|c| match c.to_digit(10) {
                        Some(digit) => char::from_u32(0x0660 + digit).unwrap_or(c),
                        None => c,
                    })
                    .collect();
            }
            let period = if hours < 12 { am } else { pm };
            if period_first {
                format!("{period}{separator}{clock}")
            } else {
                format!("{clock}{separator}{period}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hyper_shell_logic::core::night_light::Schedule;

    use super::*;
    use crate::core::night_light::NightLight;
    use crate::core::night_light::testing::{
        event_loop, headless_in, run_for, run_until, tile_state,
    };
    use crate::idle::recording_host::{Call, RecordingHost};

    // Qt 6.12.1, `toLocaleTimeString(Qt.locale(name), Locale.ShortFormat)` of 22:00, 06:05, 00:30 and 12:00 (observed
    // with `qml`, offscreen).
    #[test]
    fn short_times_as_qt_prints_them() {
        let cases: [(&str, [&str; 4]); 16] = [
            ("C", ["22:00", "06:05", "00:30", "12:00"]),
            ("POSIX", ["22:00", "06:05", "00:30", "12:00"]),
            (
                "en_US",
                [
                    "10:00\u{202f}PM",
                    "6:05\u{202f}AM",
                    "12:30\u{202f}AM",
                    "12:00\u{202f}PM",
                ],
            ),
            (
                "en_CA",
                [
                    "10:00\u{202f}p.m.",
                    "6:05\u{202f}a.m.",
                    "12:30\u{202f}a.m.",
                    "12:00\u{202f}p.m.",
                ],
            ),
            (
                "en_AU",
                [
                    "10:00\u{202f}pm",
                    "6:05\u{202f}am",
                    "12:30\u{202f}am",
                    "12:00\u{202f}pm",
                ],
            ),
            (
                "es_US",
                [
                    "10:00\u{202f}p.m.",
                    "6:05\u{202f}a.m.",
                    "12:30\u{202f}a.m.",
                    "12:00\u{202f}p.m.",
                ],
            ),
            ("en_GB", ["22:00", "06:05", "00:30", "12:00"]),
            ("de_DE", ["22:00", "06:05", "00:30", "12:00"]),
            ("fr_FR", ["22:00", "06:05", "00:30", "12:00"]),
            ("pl_PL", ["22:00", "06:05", "00:30", "12:00"]),
            ("zh_CN", ["22:00", "06:05", "00:30", "12:00"]),
            ("ja_JP", ["22:00", "6:05", "0:30", "12:00"]),
            (
                "ko_KR",
                ["오후 10:00", "오전 6:05", "오전 12:30", "오후 12:00"],
            ),
            ("zh_TW", ["下午10:00", "上午6:05", "上午12:30", "下午12:00"]),
            ("hi_IN", ["10:00 pm", "6:05 am", "12:30 am", "12:00 pm"]),
            ("ar_EG", ["١٠:٠٠ م", "٦:٠٥ ص", "١٢:٣٠ ص", "١٢:٠٠ م"]),
        ];
        for (locale, expected) in cases {
            let got = [(22, 0), (6, 5), (0, 30), (12, 0)].map(|(h, m)| short_time(locale, h, m));
            assert_eq!(got, expected, "{locale}");
        }
        // Codeset and modifier ignored; unset is C.
        assert_eq!(short_time("en_US.UTF-8", 22, 0), "10:00\u{202f}PM");
        assert_eq!(short_time("", 6, 5), "06:05");
        // `timeLabel`: not a time stays as it is (timeParts gives null).
        assert_eq!(time_label_in("C", "6:5"), "6:5");
        assert_eq!(time_label_in("C", "6:05"), "06:05");
        assert_eq!(time_label_in("en_US", "22:30"), "10:30\u{202f}PM");
    }

    /// A headless context whose Night Light tints a recording host's output with a gamma table (Night Light is
    /// offered with it).
    fn shell_with_gamma(name: &str, dry_run: bool) -> (Shell, Rc<RecordingHost>) {
        let (shell, _dir) = headless_in(name, |hooks, _| hooks.dev_dryrun = dry_run);
        let host = RecordingHost::with_outputs(&[(0, "DP-1", 4, false)]);
        shell.install_night_light(NightLight::with_compositor(&shell, Some(host.compositor())));
        (shell, host)
    }

    #[test]
    fn states_secondary_by_schedule_and_the_toggle() {
        let event_loop = event_loop();
        let (shell, host) = shell_with_gamma("tile-night", true);
        let tile = new(&shell, "nightLight");
        assert_eq!(
            tile_state(&tile),
            (
                "Night Light".into(),
                String::new(),
                "nightlight".into(),
                false,
                true
            )
        );
        assert!(tile.has_details.get());
        assert!(tile.local_effect.get());
        // Gamma acts on the compositor the shell runs in: the dry run lets it act.
        assert!(!tile.dry_run.get());

        tile.activate();
        assert!(shell.settings.night_light.get());
        run_until(&event_loop, "on", || tile.active.get());
        assert!(
            host.calls()
                .iter()
                .any(|call| matches!(call, Call::SetGamma(_, Some(_)))),
            "the compositor got a ramp"
        );
        // No schedule: no secondary label.
        assert_eq!(tile.secondary.get(), "");

        // A custom schedule, 22:00 to 06:00: "Until <end>" inside the night, "On at <start>" outside it.
        let light = shell.night_light();
        light.update(&|value| value.schedule = Schedule::Custom);
        light.minute_of_day.set(23 * 60);
        assert_eq!(
            tile.secondary.get(),
            format!("Until {}", time_label("06:00"))
        );
        light.minute_of_day.set(12 * 60);
        assert_eq!(
            tile.secondary.get(),
            format!("On at {}", time_label("22:00"))
        );
        // Off: nothing scheduled, no label (after the restart the schedule's change asked for).
        run_for(&event_loop, Duration::from_millis(400));
        run_until(&event_loop, "running", || tile.active.get());
        tile.activate();
        run_until(&event_loop, "off", || !tile.active.get());
        assert_eq!(tile.secondary.get(), "");
        assert!(!shell.settings.night_light.get());
        assert!(
            matches!(host.calls().last(), Some(Call::SetGamma(_, None))),
            "the ramp is given back"
        );
    }

    #[test]
    fn not_offered_without_gamma() {
        let (shell, _dir) = headless_in("tile-night-hidden", |_, _| {});
        let tile = new(&shell, "nightLight");
        assert!(!tile.shown.get());
        assert!(!tile.active.get());
    }
}
