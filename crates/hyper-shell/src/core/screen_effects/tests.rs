// hyper-shell, no QML counterpart: the tests of ScreenEffects: the shader text (`screen_shader::source` for the sRGB
// outputs of a `j/monitors` reply), the requests through a headless `HyprlandState` (`getoption`, then `eval` with
// `lua_set_shader`), the `previous` file and the older files, nothing applied at the start without effects, a
// configuration reload, and the stand-in path with a fixture hyprctl.
//
// Expected values: hyper-shell-logic's screenShader.js port (normalize, srgbOutputs, source, hash, luaSetShader), the
// monitors' JSON as Hyprland 0.57.2 prints `j/monitors` (src/debug/HyprCtl.cpp: `id`, `name`, `disabled`,
// `colorManagementPreset`), and the QML's apply script; never the code under test.

use std::path::Path;

use hyper_shell_logic::core::screen_shader::{self as shader, SrgbOutputs};
use hypertk_svc_hyprland::Event;
use serde_json::json;

use super::*;
use crate::core::night_light::testing::{
    event_loop, fixture_program, headless_in, program_log, run_until,
};

/// `j/monitors` of three monitors: DP-1 in sRGB mode, DP-2 in HDR (`hdr`), HDMI-A-1 without the field (a Hyprland
/// before colour management: sRGB).
fn monitors_reply() -> String {
    json!([
        { "id": 0, "name": "DP-1", "disabled": false, "colorManagementPreset": "srgb" },
        { "id": 1, "name": "DP-2", "disabled": false, "colorManagementPreset": "hdr" },
        { "id": 2, "name": "HDMI-A-1", "disabled": false }
    ])
    .to_string()
}

fn setup(name: &str) -> (Shell, std::path::PathBuf, Rc<ScreenEffects>) {
    let (shell, dir) = headless_in(name, |hooks, _| hooks.in_hyprland = true);
    shell.services.hyprland.connected.set(true);
    let effects = ScreenEffects::new(&shell);
    (shell, dir, effects)
}

/// The requests held, but HyprlandDecoration's (its `j/getoption` of the decoration's options, answered with a
/// failure).
fn requests(shell: &Shell) -> Vec<crate::services::hyprland::PendingRequest> {
    let (decoration, ours): (Vec<_>, Vec<_>) = shell
        .services
        .hyprland
        .take_requests()
        .into_iter()
        .partition(|request| request.command.starts_with("j/getoption "));
    for request in decoration {
        request.answer(Err(std::io::Error::other("not in this test")));
    }
    ours
}

/// Takes the one request held and answers it.
fn answer(shell: &Shell, command: &str, reply: std::io::Result<String>) {
    let mut requests = requests(shell);
    assert_eq!(requests.len(), 1, "one request: {requests:?}");
    let request = requests.remove(0);
    assert_eq!(request.command, command);
    request.answer(reply);
}

fn frag_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.ends_with(".frag"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn effects_are_written_set_and_cleared_through_the_ipc() {
    let (shell, dir, effects) = setup("effects-native");
    let shaders = dir.join("runtime/hyper-shell");
    // The monitors are read at the start.
    assert!(effects.in_hyprland.get());
    assert_eq!(effects.outputs.get(), None);
    assert!(!effects.available.get());
    answer(&shell, "j/monitors", Ok(monitors_reply()));
    let outputs = shader::srgb_outputs(&serde_json::Value::String(monitors_reply()));
    assert_eq!(
        outputs,
        SrgbOutputs {
            ids: vec![0.0, 2.0],
            all: false
        }
    );
    assert_eq!(effects.outputs.get(), Some(outputs.clone()));
    assert!(effects.available.get());
    // Nothing on: the shader set elsewhere is left alone (nothing asked, nothing written).
    assert_eq!(effects.wanted.get(), "");
    assert_eq!(effects.applied.get(), Some(String::new()));
    assert!(requests(&shell).is_empty());
    assert!(!shaders.exists());

    // Color inversion on: the shader for DP-1 and HDMI-A-1 only.
    effects.set_invert(true);
    assert!(effects.invert.get());
    assert!(shell.settings.invert_colors.get());
    let inverted = shader::source(Some(&json!({"invert": true})), Some(&[0.0, 2.0]));
    assert_eq!(effects.wanted.get(), inverted);
    let path = shaders.join(format!("screen-{}.frag", shader::hash(&inverted)));
    // The user's own shader is read first and kept.
    answer(
        &shell,
        "getoption decoration:screen_shader",
        Ok("str: /usr/share/hypr/shaders/own.frag\nset: true".to_owned()),
    );
    assert_eq!(
        std::fs::read_to_string(shaders.join("previous")).unwrap(),
        "/usr/share/hypr/shaders/own.frag"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), inverted);
    answer(
        &shell,
        &format!(
            "eval {}",
            shader::lua_set_shader(&path.display().to_string())
        ),
        Ok("ok".to_owned()),
    );
    assert_eq!(effects.applied.get(), Some(inverted.clone()));

    // Extra dim too: a new file, the older one dropped, the previous shader not asked again.
    effects.set_extra_dim(true);
    let both = shader::source(
        Some(&json!({"invert": true, "extraDim": true})),
        Some(&[0.0, 2.0]),
    );
    assert_eq!(effects.wanted.get(), both);
    let both_path = shaders.join(format!("screen-{}.frag", shader::hash(&both)));
    answer(
        &shell,
        &format!(
            "eval {}",
            shader::lua_set_shader(&both_path.display().to_string())
        ),
        Ok("ok".to_owned()),
    );
    assert_eq!(
        frag_files(&shaders),
        vec![format!("screen-{}.frag", shader::hash(&both))]
    );

    // Correction: a mode is remembered; "none" keeps the memory.
    effects.set_correction("protanomaly");
    assert_eq!(effects.correction.get(), "protanomaly");
    assert_eq!(shell.settings.last_color_correction.get(), "protanomaly");
    let corrected = shader::source(
        Some(&json!({"invert": true, "extraDim": true, "correction": "protanomaly"})),
        Some(&[0.0, 2.0]),
    );
    let corrected_path = shaders.join(format!("screen-{}.frag", shader::hash(&corrected)));
    answer(
        &shell,
        &format!(
            "eval {}",
            shader::lua_set_shader(&corrected_path.display().to_string())
        ),
        Ok("ok".to_owned()),
    );
    effects.set_correction("none");
    assert_eq!(effects.correction.get(), "none");
    assert_eq!(effects.effects.get().last_correction.name(), "protanomaly");
    answer(
        &shell,
        &format!(
            "eval {}",
            shader::lua_set_shader(&both_path.display().to_string())
        ),
        Ok("ok".to_owned()),
    );
    // A name that is no mode is read as none, with the default mode to turn back on (normalize).
    effects.set_correction("sepia");
    assert_eq!(effects.correction.get(), "none");
    assert_eq!(
        effects.effects.get().last_correction,
        shader::DEFAULT_CORRECTION
    );
    assert!(requests(&shell).is_empty());

    // Everything off: the user's shader set back, `previous` removed, the files dropped.
    effects.update(&|value| {
        value.invert = false;
        value.extra_dim = false;
    });
    assert_eq!(effects.wanted.get(), "");
    answer(
        &shell,
        &format!(
            "eval {}",
            shader::lua_set_shader("/usr/share/hypr/shaders/own.frag")
        ),
        Ok("ok".to_owned()),
    );
    assert!(!shaders.join("previous").exists());
    assert!(frag_files(&shaders).is_empty());
    assert_eq!(effects.applied.get(), Some(String::new()));
}

#[test]
fn a_shader_of_its_own_or_none_clears_to_nothing_and_failures_still_count_as_applied() {
    let (shell, dir, effects) = setup("effects-previous");
    let shaders = dir.join("runtime/hyper-shell");
    // Every monitor in sRGB mode: the shader needs no test.
    answer(
        &shell,
        "j/monitors",
        Ok(json!([{ "id": 3, "name": "eDP-1", "colorManagementPreset": "srgb" }]).to_string()),
    );
    effects.set_correction("grayscale");
    let gray = shader::source(Some(&json!({"correction": "grayscale"})), None);
    assert_eq!(effects.wanted.get(), gray);
    assert!(!gray.contains("wl_output"));
    // A shader of an earlier run of the shell is not the user's: nothing to set back later.
    answer(
        &shell,
        "getoption decoration:screen_shader",
        Ok(format!(
            "str: {}/screen-0123abcd.frag\nset: true",
            shaders.display()
        )),
    );
    assert_eq!(
        std::fs::read_to_string(shaders.join("previous")).unwrap(),
        ""
    );
    let path = shaders.join(format!("screen-{}.frag", shader::hash(&gray)));
    // Hyprland refuses: logged, and counted as applied (the QML sets `applied` whatever the exit).
    answer(
        &shell,
        &format!(
            "eval {}",
            shader::lua_set_shader(&path.display().to_string())
        ),
        Ok("error: the screen shader failed to compile".to_owned()),
    );
    assert_eq!(effects.applied.get(), Some(gray));
    // Off: cleared to "" (Hyprland's own shader is none).
    effects.set_correction("none");
    answer(
        &shell,
        &format!("eval {}", shader::lua_set_shader("")),
        Err(std::io::Error::other("gone")),
    );
    assert_eq!(effects.applied.get(), Some(String::new()));
}

#[test]
fn not_offered_without_an_srgb_monitor_or_outside_hyprland() {
    let (shell, _dir, effects) = setup("effects-hdr");
    answer(
        &shell,
        "j/monitors",
        Ok(json!([{ "id": 0, "name": "DP-1", "colorManagementPreset": "hdr" }]).to_string()),
    );
    assert!(!effects.available.get());
    effects.set_invert(true);
    // Not offered: nothing wanted, nothing asked.
    assert_eq!(effects.wanted.get(), "");
    assert!(requests(&shell).is_empty());

    // Without HYPRLAND_INSTANCE_SIGNATURE: not in Hyprland, the monitors not read.
    let (other, _dir) = headless_in("effects-outside", |_, _| {});
    other.services.hyprland.connected.set(true);
    let outside = ScreenEffects::new(&other);
    assert!(!outside.in_hyprland.get());
    assert!(requests(&other).is_empty());
}

#[test]
fn a_configuration_reload_sets_the_effects_again_and_monitors_are_read_again() {
    let (shell, dir, effects) = setup("effects-reload");
    let shaders = dir.join("runtime/hyper-shell");
    answer(&shell, "j/monitors", Ok(monitors_reply()));
    effects.set_invert(true);
    answer(
        &shell,
        "getoption decoration:screen_shader",
        Ok("str: [[EMPTY]]\nset: false".to_owned()),
    );
    let wanted = effects.wanted.get();
    let path = shaders.join(format!("screen-{}.frag", shader::hash(&wanted)));
    let eval = format!(
        "eval {}",
        shader::lua_set_shader(&path.display().to_string())
    );
    answer(&shell, &eval, Ok("ok".to_owned()));
    assert_eq!(
        std::fs::read_to_string(shaders.join("previous")).unwrap(),
        ""
    );

    // A monitor came: read again (and nothing set while the effects are the same).
    shell
        .services
        .hyprland
        .raw_event
        .emit(Event::parse("monitoraddedv2>>3,DP-3,a monitor").expect("an event"));
    answer(&shell, "j/monitors", Ok(monitors_reply()));
    assert!(requests(&shell).is_empty());

    // The configuration reloaded: Hyprland's own shader is back, so the effects are set again.
    shell
        .services
        .hyprland
        .raw_event
        .emit(Event::parse("configreloaded>>").expect("an event"));
    assert_eq!(effects.applied.get(), None);
    // The QML reads the monitors and applies at once, both under way together.
    let pending = requests(&shell);
    let commands: Vec<&str> = pending
        .iter()
        .map(|request| request.command.as_str())
        .collect();
    assert_eq!(commands, ["j/monitors", eval.as_str()]);
    for request in pending {
        let reply = if request.command == "j/monitors" {
            monitors_reply()
        } else {
            "ok".to_owned()
        };
        request.answer(Ok(reply));
    }
    assert_eq!(effects.applied.get(), Some(wanted));
    assert!(requests(&shell).is_empty());
}

#[test]
fn the_stand_in_runs_the_qml_apply_script() {
    let event_loop = event_loop();
    let (shell, dir) = headless_in("effects-stand-in", |hooks, dir| {
        hooks.in_hyprland = true;
        let program = fixture_program(
            dir,
            "hyprctl",
            &format!(
                r#"case "$1" in
  monitors) printf '%s' '{}' ;;
  getoption) printf 'str: [[EMPTY]]\nset: false\n' ;;
  eval) echo ok ;;
esac"#,
                monitors_reply()
            ),
        );
        hooks.hyprctl = Some(program.display().to_string());
    });
    let shaders = dir.join("runtime/hyper-shell");
    let effects = ScreenEffects::new(&shell);
    // `command -v` found the stand-in, and HYPRLAND_INSTANCE_SIGNATURE is set.
    assert!(effects.in_hyprland.get());
    run_until(&event_loop, "the monitors", || {
        effects.outputs.get().is_some()
    });
    assert!(effects.available.get());
    assert_eq!(effects.applied.get(), Some(String::new()));
    effects.set_extra_dim(true);
    let wanted = shader::source(Some(&json!({"extraDim": true})), Some(&[0.0, 2.0]));
    assert_eq!(effects.wanted.get(), wanted);
    run_until(&event_loop, "applied", || {
        effects.applied.get() == Some(wanted.clone())
    });
    let path = shaders.join(format!("screen-{}.frag", shader::hash(&wanted)));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), wanted);
    assert_eq!(
        std::fs::read_to_string(shaders.join("previous")).unwrap(),
        ""
    );
    // hyprctl's own command lines.
    let log = program_log(&dir, "hyprctl");
    assert_eq!(log[0], "monitors -j");
    assert_eq!(log[1], "getoption decoration:screen_shader");
    assert_eq!(
        log[2],
        format!(
            "eval {}",
            shader::lua_set_shader(&path.display().to_string())
        )
    );
    // Off: cleared to the (empty) previous shader.
    effects.set_extra_dim(false);
    run_until(&event_loop, "cleared", || {
        effects.applied.get() == Some(String::new())
    });
    run_until(&event_loop, "the clearing logged", || {
        program_log(&dir, "hyprctl").len() == 4
    });
    assert_eq!(
        program_log(&dir, "hyprctl")[3],
        format!("eval {}", shader::lua_set_shader(""))
    );
    assert!(!path.exists());
}
