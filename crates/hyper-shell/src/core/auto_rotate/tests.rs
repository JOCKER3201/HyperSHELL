// hyper-shell, no QML counterpart: the tests of AutoRotate: HyperDE's rotation file read and followed (AutoRotate.qml:
// `available === true`, `on !== false`, `active === true`, `{}` for a missing or broken file), and the switch flipped
// through a fixture `hyperde` (`hyperde rotation on|off`).

use super::*;
use crate::core::night_light::testing::{
    event_loop, fixture_program, headless_in, program_log, run_until,
};

#[test]
fn the_file_is_read_and_followed() {
    let event_loop = event_loop();
    let (shell, dir) = headless_in("rotation", |hooks, dir| {
        std::fs::write(
            dir.join("rotation.json"),
            r#"{"available": true, "on": true, "active": false}"#,
        )
        .unwrap();
        hooks.rotation_file = Some(dir.join("rotation.json"));
    });
    let rotate = AutoRotate::new(&shell);
    assert!(rotate.available.get());
    assert!(rotate.is_on.get());
    assert!(!rotate.active.get());

    // HyperDE turns it off and goes into tablet mode (an atomic replace, as HyperDE writes).
    std::fs::write(
        dir.join("next.json"),
        r#"{"available": true, "on": false, "active": true}"#,
    )
    .unwrap();
    std::fs::rename(dir.join("next.json"), dir.join("rotation.json")).unwrap();
    run_until(&event_loop, "the change", || !rotate.is_on.get());
    assert!(rotate.active.get());

    // Broken: `{}` (not available, on).
    std::fs::write(dir.join("rotation.json"), "{ not json").unwrap();
    run_until(&event_loop, "the broken file", || !rotate.available.get());
    assert!(rotate.is_on.get());
    assert_eq!(rotate.info.get(), serde_json::json!({}));

    // Gone: `{}`; back: read again.
    std::fs::remove_file(dir.join("rotation.json")).unwrap();
    std::fs::write(dir.join("next.json"), r#"{"available": true}"#).unwrap();
    std::fs::rename(dir.join("next.json"), dir.join("rotation.json")).unwrap();
    run_until(&event_loop, "the file back", || rotate.available.get());
}

#[test]
fn without_hyperde_it_is_not_available() {
    let (shell, _dir) = headless_in("rotation-none", |_, _| {});
    let rotate = AutoRotate::new(&shell);
    assert!(!rotate.available.get());
    assert!(rotate.is_on.get());
    let (shell, _dir) = headless_in("rotation-missing", |hooks, dir| {
        hooks.rotation_file = Some(dir.join("no-such-dir/rotation.json"));
    });
    assert!(!AutoRotate::new(&shell).available.get());
}

#[test]
fn toggle_runs_hyperde_rotation() {
    let event_loop = event_loop();
    let (shell, dir) = headless_in("rotation-toggle", |hooks, dir| {
        std::fs::write(
            dir.join("rotation.json"),
            r#"{"available": true, "on": true}"#,
        )
        .unwrap();
        hooks.rotation_file = Some(dir.join("rotation.json"));
        // A stand-in hyperde that writes the state as HyperDE would.
        let program = fixture_program(
            dir,
            "hyperde",
            r#"if [ "$2" = on ]; then on=true; else on=false; fi
printf '{"available": true, "on": %s}' "$on" > "$DIR/next.json" && mv "$DIR/next.json" "$DIR/rotation.json""#,
        );
        hooks.hyperde = Some(program.display().to_string());
    });
    let rotate = AutoRotate::new(&shell);
    rotate.toggle();
    run_until(&event_loop, "off", || !rotate.is_on.get());
    rotate.toggle();
    run_until(&event_loop, "on", || rotate.is_on.get());
    assert_eq!(
        program_log(&dir, "hyperde"),
        ["rotation off", "rotation on"]
    );
}
