// Ported from hyper-shell (Apache-2.0):
//   Core/ScreenEffects.qml
// See LICENSES/Apache-2.0.txt.
//
// The screen effects of quick settings: Color inversion, Color correction and Extra dim (SystemUI's
// ColorInversionTile, ColorCorrectionTile, ReduceBrightColorsTile), which Android applies as colour matrices on the
// whole display. Here Hyprland draws them: the effects are composed into one fragment shader (screen_shader.js),
// written to $XDG_RUNTIME_DIR/hyper-shell/screen-<hash>.frag and set as the compositor's decoration:screen_shader; with
// no effect on, the shader is cleared. Hyprland has one screen shader: a shader set elsewhere is replaced while an
// effect is on (and left alone while none has been on). The shell applies the saved effects when it starts and after
// Hyprland reloads its configuration, and leaves the shader as it is when it quits, so a restart does not flash the
// screen. The effects act only on the compositor the shell runs in, so the dry run does not hold them back.
//
// The matrices are for sRGB, and Hyprland runs the screen shader after its colour management to each monitor's mode:
// the shader acts only on the monitors in sRGB mode (`j/monitors`, colorManagementPreset "srgb", read again when
// monitors come, go or the configuration reloads) and passes the others (HDR, wide gamut) through untouched; with no
// monitor in sRGB mode the tiles are not offered.
//
// PORT: native (PORT-MAP section 3: `hyprctl eval` of the screen shader → the IPC): the shader is still Hyprland's
// `decoration:screen_shader` (composed by `screen_shader::source` for the sRGB outputs), written as the QML writes it
// (`$XDG_RUNTIME_DIR/hyper-shell/screen-<hash>.frag`, replaced whole, `previous` kept for the user's own shader, older
// files dropped) with std's file functions, and set through `HyprlandState::request` with `getoption
// decoration:screen_shader` and `eval <screen_shader::lua_set_shader(path)>` (the Lua the QML gave `hyprctl eval`);
// `hyprctl monitors -j` is the `j/monitors` request. A reply is judged as the QML judges hyprctl's: a failure when it
// says "error" (hyprctl's exit status 7 for a reply starting with "error:", else 0), or when the request itself failed
// (its error's text in place of the exit status). With `HYPER_SHELL_HYPRCTL` set, the QML's path: the apply script
// through `sh` with that program. `hyprctlFound` becomes "Hyprland's IPC answers" (`HyprlandState::connected`; the
// stand-in: the program exists). The settings are the split keys (`invert-colors`, `color-correction`,
// `last-color-correction`, `extra-dim`, `extra-dim-intensity`).
//
// Owner: p2-tiles-display.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::screen_shader::{
    self as shader, CORRECTIONS, Correction, Effects, SrgbOutputs,
};
use hypertk::core::EventLoop;
use hypertk::{Memo, Prop, Subscription, batch};
use hypertk_svc_desktop::ProcessBuilder;
use serde_json::{Value, json};

use crate::context::Shell;
use crate::core::settings::Settings;
use crate::services::hyprland::HyprlandState;

/// The apply script of the QML (`applyScript`): $1 the directory, $2 the file ("" to clear), $3 its text, $4 hyprctl,
/// $5 the Lua with @PATH@ for the path. The first effect keeps the shader set before it (the user's own, from
/// Hyprland's configuration) in $1/previous, which lives as long as the session, and clearing sets that one back. The
/// file is replaced whole, and the files of earlier shaders are dropped.
const APPLY_SCRIPT: &str = concat!(
    "mkdir -p \"$1\" || exit 1\n",
    "if [ -n \"$2\" ]; then\n",
    "    if [ ! -e \"$1/previous\" ]; then\n",
    "        prev=$(\"$4\" getoption decoration:screen_shader | sed -n \"s/^str: //p\")\n",
    "        case $prev in \"$1\"/* | \"[[EMPTY]]\") prev= ;; esac\n",
    "        printf \"%s\" \"$prev\" > \"$1/previous\"\n",
    "    fi\n",
    "    printf \"%s\" \"$3\" > \"$2.tmp\" && mv -f \"$2.tmp\" \"$2\" || exit 1\n",
    "    target=$2\n",
    "else\n",
    "    target=$(cat \"$1/previous\" 2> /dev/null)\n",
    "    rm -f \"$1/previous\"\n",
    "fi\n",
    "for f in \"$1\"/screen-*.frag; do [ \"$f\" = \"$2\" ] || rm -f \"$f\"; done\n",
    "escaped=$(printf \"%s\" \"$target\" | sed 's/[\\\\\"]/\\\\&/g')\n",
    "exec \"$4\" eval \"${5%%@PATH@*}$escaped${5#*@PATH@}\""
);

/// The screen effects of quick settings: Color inversion, Color correction and Extra dim, drawn by Hyprland's screen
/// shader on the outputs in sRGB mode.
pub struct ScreenEffects {
    /// `inHyprland`: the IPC answers (or the stand-in exists) and `HYPRLAND_INSTANCE_SIGNATURE` is set.
    pub in_hyprland: Memo<bool>,
    /// `outputs`: the monitors in sRGB mode, `None` until read.
    pub outputs: Prop<Option<SrgbOutputs>>,
    /// `available`: in Hyprland with a monitor in sRGB mode.
    pub available: Memo<bool>,
    /// `effects`: `screenShader.normalize` of the keys.
    pub effects: Memo<Effects>,
    /// `invert`.
    pub invert: Memo<bool>,
    /// `correction`: "none" or a mode's name.
    pub correction: Memo<String>,
    /// `extraDim`.
    pub extra_dim: Memo<bool>,
    /// `wanted`: the shader text the effects need, "" for none.
    pub wanted: Memo<String>,
    /// `applied`: the text last given to Hyprland (`None`: nothing yet).
    pub applied: Prop<Option<String>>,
    keys: Rc<Settings>,
    hyprland: Rc<HyprlandState>,
    /// `HYPER_SHELL_HYPRCTL`: the QML's program path.
    stand_in: Option<String>,
    /// `directory`.
    directory: PathBuf,
    /// `monitorReader.running`, `monitorReader.again`.
    reading: Cell<bool>,
    again: Cell<bool>,
    /// `applier.running`.
    applying: Cell<bool>,
    subscriptions: RefCell<Vec<Subscription>>,
    this: Weak<ScreenEffects>,
}

/// The saved effects as the QML's object (`Settings.screenEffects`).
fn effects_json(effects: &Effects) -> Value {
    json!({
        "invert": effects.invert,
        "correction": effects.correction.name(),
        "lastCorrection": effects.last_correction.name(),
        "extraDim": effects.extra_dim,
        "extraDimIntensity": effects.extra_dim_intensity,
    })
}

/// A mode by its name ("none" or not a mode: `None`).
fn correction_named(name: &str) -> Option<Correction> {
    CORRECTIONS
        .into_iter()
        .find(|correction| correction.name() == name)
}

/// `/error/i.test(said)`.
fn says_error(said: &str) -> bool {
    said.to_lowercase().contains("error")
}

/// The value `getoption decoration:screen_shader` printed (`sed -n "s/^str: //p"`, newlines at the end stripped as a
/// command substitution strips them).
fn option_text(reply: &str) -> String {
    let lines: Vec<&str> = reply
        .split('\n')
        .filter_map(|line| line.strip_prefix("str: "))
        .collect();
    lines.join("\n").trim_end_matches('\n').to_owned()
}

impl ScreenEffects {
    /// The singleton (`ShellContext::screen_effects`); reads the monitors and applies the saved effects.
    pub fn new(shell: &Shell) -> Rc<ScreenEffects> {
        let keys = shell.settings.clone();
        let hyprland = shell.services.hyprland.clone();
        let stand_in = shell.hooks.hyprctl.clone();
        let signature = shell.hooks.in_hyprland;
        let in_hyprland = match &stand_in {
            Some(program) => {
                let found = hypertk_svc_desktop::files::find_program(program).is_some();
                Prop::new(found && signature).read_only()
            }
            None => {
                let connected = hyprland.connected.clone();
                Memo::new(move || connected.get() && signature)
            }
        };
        let outputs: Prop<Option<SrgbOutputs>> = Prop::new(None);
        let available = {
            let (in_hyprland, outputs) = (in_hyprland.clone(), outputs.clone());
            Memo::new(move || {
                in_hyprland.get()
                    && outputs.with(|outputs| {
                        outputs
                            .as_ref()
                            .is_some_and(|outputs| !outputs.ids.is_empty())
                    })
            })
        };
        let effects = {
            let keys = keys.clone();
            Memo::new(move || {
                shader::normalize(Some(&json!({
                    "invert": keys.invert_colors.get(),
                    "correction": keys.color_correction.get(),
                    "lastCorrection": keys.last_color_correction.get(),
                    "extraDim": keys.extra_dim.get(),
                    "extraDimIntensity": keys.extra_dim_intensity.get(),
                })))
            })
        };
        let invert = {
            let effects = effects.clone();
            Memo::new(move || effects.with(|effects| effects.invert))
        };
        let correction = {
            let effects = effects.clone();
            Memo::new(move || effects.with(|effects| effects.correction.name().to_owned()))
        };
        let extra_dim = {
            let effects = effects.clone();
            Memo::new(move || effects.with(|effects| effects.extra_dim))
        };
        let wanted = {
            let (effects, available, outputs) =
                (effects.clone(), available.clone(), outputs.clone());
            Memo::new(move || {
                let saved = effects_json(&effects.get());
                if shader::is_identity(Some(&saved)) || !available.get() {
                    return String::new();
                }
                outputs.with(|outputs| {
                    let outputs = outputs.as_ref().expect("available needs the outputs");
                    let only = (!outputs.all).then_some(outputs.ids.as_slice());
                    shader::source(Some(&saved), only)
                })
            })
        };
        let directory = shell
            .hooks
            .runtime_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join("hyper-shell");
        let this = Rc::new_cyclic(|this: &Weak<ScreenEffects>| ScreenEffects {
            in_hyprland,
            outputs,
            available,
            effects,
            invert,
            correction,
            extra_dim,
            wanted,
            applied: Prop::new(None),
            keys,
            hyprland,
            stand_in,
            directory,
            reading: Cell::new(false),
            again: Cell::new(false),
            applying: Cell::new(false),
            subscriptions: RefCell::new(Vec::new()),
            this: this.clone(),
        });
        this.connect();
        this
    }

    fn connect(&self) {
        let mut subscriptions = Vec::new();
        let weak = || self.this.clone();
        // `onWantedChanged: apply()`.
        {
            let weak = weak();
            subscriptions.push(self.wanted.on_change(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.apply();
                }
            }));
        }
        // `onInHyprlandChanged: readMonitors()`.
        {
            let weak = weak();
            subscriptions.push(self.in_hyprland.on_change(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.read_monitors();
                }
            }));
        }
        // `Settings.onReadyChanged: apply()`.
        {
            let weak = weak();
            subscriptions.push(self.keys.ready.on_change(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.apply();
                }
            }));
        }
        // A reload of Hyprland's configuration puts its own screen_shader back: the effects are set again. It may
        // also change a monitor's colour mode, as a monitor coming or going changes the monitors.
        {
            let weak = weak();
            subscriptions.push(self.hyprland.raw_event.connect(move |event| {
                let Some(this) = weak.upgrade() else {
                    return;
                };
                let name = event.name();
                if name == "configreloaded" {
                    if !this.wanted.get_untracked().is_empty() {
                        this.applied.set(None);
                    }
                    this.read_monitors();
                    this.apply();
                } else if matches!(
                    name,
                    "monitoradded" | "monitorremoved" | "monitoraddedv2" | "monitorremovedv2"
                ) {
                    this.read_monitors();
                }
            }));
        }
        *self.subscriptions.borrow_mut() = subscriptions;
        // `hyprctlFound` turning true at the start reads the monitors in the QML.
        if self.in_hyprland.get_untracked() {
            self.read_monitors();
        }
    }

    /// `update(changes)`: the effects with some values changed, written to their keys.
    pub fn update(&self, change: &dyn Fn(&mut Effects)) {
        let mut effects = self.effects.get_untracked();
        change(&mut effects);
        // One assignment of `Settings.screenEffects` in the QML: the keys change together.
        batch(|| {
            self.keys.invert_colors.set(effects.invert);
            self.keys
                .color_correction
                .set(effects.correction.name().to_owned());
            self.keys
                .last_color_correction
                .set(effects.last_correction.name().to_owned());
            self.keys.extra_dim.set(effects.extra_dim);
            self.keys
                .extra_dim_intensity
                .set(effects.extra_dim_intensity);
        });
    }

    /// `setInvert(on)`.
    pub fn set_invert(&self, on: bool) {
        self.update(&|effects| effects.invert = on);
    }

    /// `setExtraDim(on)`.
    pub fn set_extra_dim(&self, on: bool) {
        self.update(&|effects| effects.extra_dim = on);
    }

    /// `setCorrection(mode)`: a mode's name, or "none"; a mode is remembered for the tile to turn back on.
    pub fn set_correction(&self, mode: &str) {
        if mode == "none" {
            self.update(&|effects| effects.correction = Correction::None);
            return;
        }
        // `Settings.screenEffects` takes any text; normalize reads what is not a mode as none, and the mode to turn
        // back on as the default.
        let chosen = correction_named(mode);
        self.update(&|effects| {
            effects.correction = chosen.unwrap_or(Correction::None);
            effects.last_correction = chosen.unwrap_or(shader::DEFAULT_CORRECTION);
        });
    }

    /// `readMonitors()`.
    pub fn read_monitors(&self) {
        if !self.in_hyprland.get_untracked() {
            return;
        }
        if self.reading.get() {
            self.again.set(true);
            return;
        }
        self.reading.set(true);
        let weak = self.this.clone();
        let done = move |reply: std::io::Result<String>| {
            let Some(this) = weak.upgrade() else {
                return;
            };
            // `onStreamFinished`: whatever was printed (nothing on a failure).
            let text = reply.unwrap_or_default();
            this.outputs
                .set(Some(shader::srgb_outputs(&Value::String(text))));
            this.reading.set(false);
            // `onExited`.
            if this.again.replace(false) {
                this.read_monitors();
            } else {
                this.apply();
            }
        };
        match &self.stand_in {
            Some(program) => crate::services::hyprland::run_stand_in(
                EventLoop::current().as_ref(),
                program,
                &["monitors", "-j"],
                done,
            ),
            None => self.hyprland.request("j/monitors", done),
        }
    }

    /// `apply()`.
    pub fn apply(&self) {
        let wanted = self.wanted.get_untracked();
        if !self.in_hyprland.get_untracked()
            || self.outputs.with(Option::is_none)
            || !self.keys.ready.get_untracked()
            || self.applying.get()
            || self.applied.get_untracked().as_deref() == Some(wanted.as_str())
        {
            return;
        }
        // At the start with no effect on, a screen shader set elsewhere (the user's own) is left alone.
        if self.applied.get_untracked().is_none() && wanted.is_empty() {
            self.applied.set(Some(String::new()));
            return;
        }
        let path = (!wanted.is_empty()).then(|| {
            self.directory
                .join(format!("screen-{}.frag", shader::hash(&wanted)))
        });
        self.applying.set(true);
        match &self.stand_in {
            Some(program) => self.apply_with_program(program, path.as_deref(), wanted),
            None => self.apply_natively(path, wanted),
        }
    }

    /// The applier's exit: a failure logged, `applied` set, and the effects applied again (they may have changed
    /// while it ran).
    fn finish_apply(&self, target: String, code: &str, said: &str) {
        let said = said.trim();
        if code != "0" || says_error(said) {
            log::warn!("screen effects: setting the screen shader failed ({code}): {said}");
        }
        self.applying.set(false);
        self.applied.set(Some(target));
        self.apply();
    }

    /// The QML's path: the apply script through `sh` with the stand-in.
    fn apply_with_program(&self, program: &str, path: Option<&Path>, wanted: String) {
        let path_text = path
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let argv = vec![
            "sh".to_owned(),
            "-c".to_owned(),
            APPLY_SCRIPT.to_owned(),
            "sh".to_owned(),
            self.directory.display().to_string(),
            path_text,
            wanted.clone(),
            program.to_owned(),
            shader::lua_set_shader("@PATH@"),
        ];
        let Some(event_loop) = EventLoop::current() else {
            self.finish_apply(wanted, "-1", "no event loop");
            return;
        };
        match hypertk_svc_desktop::process::run(&event_loop, ProcessBuilder::new(argv)) {
            Ok(output) => {
                let weak = self.this.clone();
                event_loop
                    .spawn_local(async move {
                        let output = output.await;
                        if let Some(this) = weak.upgrade() {
                            let code = match (output.exit.code, output.exit.signal) {
                                (Some(code), _) => code,
                                (None, Some(signal)) => 128 + signal,
                                (None, None) => -1,
                            };
                            let said = format!(
                                "{}{}",
                                String::from_utf8_lossy(&output.stdout),
                                String::from_utf8_lossy(&output.stderr)
                            );
                            this.finish_apply(wanted, &code.to_string(), &said);
                        }
                    })
                    .detach();
            }
            Err(error) => self.finish_apply(wanted, "-2", &error.to_string()),
        }
    }

    /// Native: the file written with std, the option read and set through Hyprland's IPC.
    fn apply_natively(&self, path: Option<PathBuf>, wanted: String) {
        if let Err(error) = std::fs::create_dir_all(&self.directory) {
            self.finish_apply(
                wanted,
                "1",
                &format!("mkdir: {}: {error}", self.directory.display()),
            );
            return;
        }
        match path {
            Some(path) => {
                if self.directory.join("previous").exists() {
                    self.write_shader(path, wanted);
                    return;
                }
                // The shader set before the first effect (the user's own) is kept for clearing.
                let weak = self.this.clone();
                self.hyprland
                    .request("getoption decoration:screen_shader", move |reply| {
                        let Some(this) = weak.upgrade() else {
                            return;
                        };
                        let mut previous = option_text(&reply.unwrap_or_default());
                        let own = format!("{}/", this.directory.display());
                        if previous.starts_with(&own) || previous == "[[EMPTY]]" {
                            previous.clear();
                        }
                        if let Err(error) =
                            std::fs::write(this.directory.join("previous"), previous)
                        {
                            log::debug!("screen effects: previous: {error}");
                        }
                        this.write_shader(path, wanted);
                    });
            }
            None => {
                let previous_file = self.directory.join("previous");
                let target = std::fs::read_to_string(&previous_file).unwrap_or_default();
                let _ = std::fs::remove_file(&previous_file);
                self.drop_old_files(None);
                self.set_option(target, wanted);
            }
        }
    }

    /// The shader's file replaced whole, the older ones dropped, then set.
    fn write_shader(&self, path: PathBuf, wanted: String) {
        let mut temporary = path.clone().into_os_string();
        temporary.push(".tmp");
        let temporary = PathBuf::from(temporary);
        let written =
            std::fs::write(&temporary, &wanted).and_then(|()| std::fs::rename(&temporary, &path));
        if let Err(error) = written {
            self.finish_apply(wanted, "1", &format!("{}: {error}", path.display()));
            return;
        }
        self.drop_old_files(Some(&path));
        self.set_option(path.display().to_string(), wanted);
    }

    /// `for f in "$1"/screen-*.frag; do [ "$f" = "$2" ] || rm -f "$f"; done`.
    fn drop_old_files(&self, keep: Option<&Path>) {
        let Ok(entries) = std::fs::read_dir(&self.directory) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("screen-")
                && name.ends_with(".frag")
                && Some(entry.path().as_path()) != keep
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// `hyprctl eval` of the Lua that sets the option to `target` ("" clears it).
    fn set_option(&self, target: String, wanted: String) {
        let weak = self.this.clone();
        self.hyprland.request(
            &format!("eval {}", shader::lua_set_shader(&target)),
            move |reply| {
                let Some(this) = weak.upgrade() else {
                    return;
                };
                match reply {
                    Ok(said) => {
                        // hyprctl's exit status for this reply.
                        let code = if said.starts_with("error:") { "7" } else { "0" };
                        this.finish_apply(wanted, code, &said);
                    }
                    Err(error) => this.finish_apply(wanted, &error.to_string(), ""),
                }
            },
        );
    }
}

#[cfg(test)]
mod tests;
