// Ported from hyper-shell (Apache-2.0):
//   Core/Torch.qml
// See LICENSES/Apache-2.0.txt.
//
// The flashlight (SystemUI's FlashlightTile, FlashlightController): a torch LED of the kernel's LED class under
// /sys/class/leds (HYPER_SHELL_LEDS_DIR names another directory, a stand-in tree for trying it), "<device>:torch" or
// "<device>:flash" or with a flash_strobe file (torch.js). Offered only where such a LED's brightness can be written by
// the user (most machines have no torch, and a LED's files are often root's). Turning it on writes max_brightness, off
// writes 0.
//
// PORT: native: hypertk-svc-hardware's LEDs (`list_leds`, `pick_torch` as `torch.js` picks, `Led::set` with
// `BrightnessWriter::Sysfs`: the file, as the QML's `printf > brightness`) under `HYPER_SHELL_LEDS_DIR`
// (a stand-in tree laid out as /sys/class/leds) or /sys/class/leds; the QML's `sh` listing and writer have no
// counterpart. svc-hardware finds LEDs at `<sys>/class/leds`: a directory that does not end in `class/leds` is listed
// and written with std's file functions by the same rules (svc-hardware's `list_leds`: the names in order, a missing or
// zero `max_brightness` counted as 1, a missing `brightness` as 0, writable by `access(W_OK)`). The listing is read
// at once (sysfs answers without blocking), where the QML waited for its `sh`. A refused write logs
// `flashlight: {error}` and rescans; every write rescans, as the QML's writer does when it exits.
//
// Owner: p2-tiles-display.

use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::torch::{self as torch_js, Led};
use hypertk::core::EventLoop;
use hypertk::{Memo, Prop};
use hypertk_svc_hardware::{BrightnessWriter, LedInfo, Roots};

use crate::context::Shell;

/// The LED class the kernel offers.
const SYSTEM_LEDS: &str = "/sys/class/leds";

/// The flashlight: a torch LED of the kernel's LED class.
pub struct Torch {
    /// `directory`: `HYPER_SHELL_LEDS_DIR`, else `/sys/class/leds`.
    pub directory: String,
    /// `led`: the LED used, `None` for none.
    pub led: Prop<Option<Led>>,
    /// `available`.
    pub available: Memo<bool>,
    /// `on`: its brightness is above 0.
    pub on: Memo<bool>,
    /// svc-hardware's roots for `directory`, when it is laid out as `<sys>/class/leds`.
    roots: Option<Roots>,
    this: Weak<Torch>,
}

/// The roots whose `class/leds` is `directory`.
fn roots_of(directory: &Path) -> Option<Roots> {
    let class = directory.parent()?;
    if directory.file_name()? != "leds" || class.file_name()? != "class" {
        return None;
    }
    Some(Roots::new(class.parent()?, "/dev"))
}

/// svc-hardware's `list_leds` rules for a directory not laid out as `<sys>/class/leds`.
fn list_leds_in(directory: &Path) -> Vec<LedInfo> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let number =
        |path: PathBuf| -> Option<u32> { std::fs::read_to_string(path).ok()?.trim().parse().ok() };
    names
        .into_iter()
        .map(|name| {
            let dir = directory.join(&name);
            let mut files: Vec<String> = std::fs::read_dir(&dir)
                .map(|entries| {
                    entries
                        .flatten()
                        .map(|entry| entry.file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();
            files.sort();
            let writable =
                rustix::fs::access(dir.join("brightness"), rustix::fs::Access::WRITE_OK).is_ok();
            LedInfo {
                name,
                files,
                writable,
                max_brightness: number(dir.join("max_brightness"))
                    .filter(|max| *max > 0)
                    .unwrap_or(1),
                brightness: number(dir.join("brightness")).unwrap_or(0),
            }
        })
        .collect()
}

impl Torch {
    /// The singleton (`ShellContext::torch`); scans at once.
    pub fn new(shell: &Shell) -> Rc<Torch> {
        let directory = shell
            .hooks
            .leds_dir
            .as_ref()
            .map_or_else(|| SYSTEM_LEDS.to_owned(), |dir| dir.display().to_string());
        let led: Prop<Option<Led>> = Prop::new(None);
        let available = {
            let led = led.clone();
            Memo::new(move || led.with(Option::is_some))
        };
        let on = {
            let led = led.clone();
            Memo::new(move || led.with(|led| led.as_ref().is_some_and(|led| led.brightness > 0.0)))
        };
        let roots = roots_of(Path::new(&directory));
        let torch = Rc::new_cyclic(|this: &Weak<Torch>| Torch {
            directory,
            led,
            available,
            on,
            roots,
            this: this.clone(),
        });
        torch.rescan();
        torch
    }

    /// `rescan()`.
    pub fn rescan(&self) {
        let leds = match &self.roots {
            Some(roots) => hypertk_svc_hardware::list_leds(roots).unwrap_or_default(),
            None => list_leds_in(Path::new(&self.directory)),
        };
        let picked = hypertk_svc_hardware::pick_torch(&leds, true).map(|led| Led {
            name: led.name.clone(),
            files: led.files.clone(),
            writable: led.writable,
            max_brightness: f64::from(led.max_brightness),
            brightness: f64::from(led.brightness),
        });
        debug_assert!(
            picked
                .as_ref()
                .is_none_or(|led| torch_js::is_torch(&led.name, &led.files) && led.writable)
        );
        self.led.set(picked);
    }

    /// `setOn(value)`: max_brightness or 0. Callers go through the tile's `run()`.
    pub fn set_on(&self, on: bool) {
        let Some(led) = self.led.get_untracked() else {
            return;
        };
        let value = if on { led.max_brightness as u32 } else { 0 };
        match &self.roots {
            Some(roots) => {
                let opened = hypertk_svc_hardware::Led::open(roots, &led.name);
                let (Some(event_loop), Ok(device)) = (EventLoop::current(), opened.as_ref()) else {
                    match opened {
                        Err(error) => log::warn!("flashlight: {error}"),
                        Ok(_) => log::warn!("flashlight: no event loop to write {} on", led.name),
                    }
                    self.rescan();
                    return;
                };
                let (device, writer, weak) = (
                    device.clone(),
                    BrightnessWriter::Sysfs(roots.clone()),
                    self.this.clone(),
                );
                event_loop
                    .spawn_local(async move {
                        if let Err(error) = device.set(value, &writer).await {
                            log::warn!("flashlight: {error}");
                        }
                        if let Some(torch) = weak.upgrade() {
                            torch.rescan();
                        }
                    })
                    .detach();
            }
            None => {
                let file = Path::new(&self.directory)
                    .join(&led.name)
                    .join("brightness");
                if let Err(error) = std::fs::write(&file, value.to_string()) {
                    log::warn!("flashlight: {}: {error}", file.display());
                }
                self.rescan();
            }
        }
    }
}

#[cfg(test)]
mod tests;
