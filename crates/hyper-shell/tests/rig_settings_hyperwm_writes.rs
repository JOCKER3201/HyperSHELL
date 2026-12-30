// hyper-shell, no QML counterpart: the settings application's write path into HyperWM's `hyperwm.lua` end to end, with
// the real compositor (the settings specification's sections 6.2 to 6.5; contract C of HyperWM's loader and the
// settings' data layer). The shell starts in a rig of its own with the test's private settings directories
// (`HYPERDE_CONFIG_DIR` and the others under the test's directory, never the machine's); the settings window is
// operated with `hypertk-pointer` and `hypertk-keyboard`, and what it wrote is read back from the files, from
// HyperWM's provenance report (`hyperctl -j configsources`), from `hyperctl getoption` and from the application's own
// layout report (rows, badges, lock reasons, the snackbar):
// - a value set in a module of `hyperwm.lua.d` is written there, in place, keeping the module's comment;
// - a value that comes from HyperWM's packaged defaults is inserted into the main file, and a reset (the Advanced
//   page's reset button) removes that field again, so the defaults' value applies; a reset of the module's value
//   removes its field and comment;
// - a list entry of the packaged defaults is removed with `hyperwm.remove(list, identity)` appended to the main file,
//   and it disappears from `j/configsources`;
// - a value HyperWM refuses is reported in the snackbar as "Not applied: <file>:<line>: <message>";
// - HyperWM's rows are read-only ("HyperWM is not running") for a settings application that finds no HyperWM;
// - with `misc:disable_autoreload` the row says "saved; applies at the next reload" until a reload by hand.
//
// Run: cargo test --offline -p hyper-shell --test rig_settings_hyperwm_writes -- --ignored --test-threads=1, with
// `HYPERTK_RIG_HYPERCTL` set, the helper programs as `HYPERTK_POINTER` and `HYPERTK_KEYBOARD`, `-p hyper-settings`
// built into the same target directory, and `HYPERTK_TEST_REAL_GPU=1` for the GPU.
//
// Owner: settings-e2e.

mod common;
mod settings_support;

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use serde_json::Value;
use settings_support::{
    CloseSettingsOnDrop, Rect, click_in_window, layout, option, report_row, settings, wait_for,
};

/// A pointer-first desk (the rig has no touch screen).
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

/// The option the module sets (a switch on the Accessibility page).
const HIDE: &str = "cursor.hide_on_key_press";
/// The option HyperWM's packaged defaults set (a switch on the Keyboard page).
const NUMLOCK: &str = "input.numlock_by_default";
/// HyperWM's workspace rules (the Advanced page's list row).
const WORKSPACE_RULES: &str = "lists.workspace_rules";
/// The test's module of `hyperwm.lua`.
const MODULE: &str = "hyperwm.lua.d/10-cursor.lua";
/// The module's text: the option's literal carries a comment on its line.
const MODULE_TEXT: &str =
    "-- A module of the test: the settings application edits the option where it is set.
hyperwm.config{
    cursor = {
        hide_on_key_press = false, -- the module's own comment
    },
}
";
/// HyperWM's packaged defaults for the test: an option and a list entry that no user file sets.
const DEFAULTS_TEXT: &str = r#"-- The test's packaged defaults for HyperWM.
hyperwm.config{ input = { numlock_by_default = true } }
hyperwm.add("workspace_rules", { workspace = "7", persistent = true })
"#;

/// The shell with the Settings module, the layout report on, HyperWM's Lua `hyperwm` appended to the rig's
/// `hyperwm.lua` and the settings files `files` written into the test's settings directory.
fn start(dir: &Path, hyperwm: &str, files: &[(&str, &str)]) -> common::RunningShell {
    common::start_shell_with(common::ShellStart {
        dir: Some(dir.to_owned()),
        env: vec![
            ("HYPER_SHELL_INPUT".to_owned(), INPUT.to_owned()),
            ("HYPER_SHELL_DEV".to_owned(), "1".to_owned()),
            ("HYPER_SHELL_MODULES".to_owned(), "Settings".to_owned()),
        ],
        hyperwm: hyperwm.to_owned(),
        files: files
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect(),
        timeout: Duration::from_secs(40),
        ..common::ShellStart::default()
    })
}

/// A file's text ('' when missing).
fn text_of(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// Whether two paths name the same file (HyperWM reports absolute paths, possibly the real ones).
fn same_file(reported: &str, path: &Path) -> bool {
    let reported = Path::new(reported);
    reported == path
        || match (reported.canonicalize(), path.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
}

/// The file and value HyperWM's provenance report gives for `key` (`None` while no file sets it).
fn origin_of(key: &str) -> Option<(String, Value)> {
    let source = common::hyperwm_option_source(key)?;
    Some((
        source["origin"]["file"].as_str()?.to_owned(),
        source["value"].clone(),
    ))
}

/// Waits until HyperWM's provenance report names `file` as the winner of `key` with `value`.
fn wait_for_origin(key: &str, file: &Path, value: &Value) -> bool {
    wait_for(Duration::from_secs(10), || {
        origin_of(key)
            .is_some_and(|(origin, written)| same_file(&origin, file) && written == *value)
    })
}

/// HyperWM's boolean option (`hyperctl getoption`; a boolean answers with `bool`, or `int` 0/1).
fn option_bool(name: &str) -> Option<bool> {
    let value = option(name);
    value.as_bool().or_else(|| value.as_i64().map(|n| n != 0))
}

/// The lines of `hyperctl configerrors` that name `path`.
fn errors_naming(path: &Path) -> Vec<String> {
    let real = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    common::hyperctl(&["configerrors"])
        .lines()
        .filter(|line| {
            line.contains(&format!("{}:", path.display()))
                || line.contains(&format!("{}:", real.display()))
        })
        .map(str::to_owned)
        .collect()
}

/// `hypertk-keyboard STEPS...` into the focused client (the settings window).
fn keyboard(steps: &[&str]) {
    let status = common::rig_command(common::hypertk_program(
        "hypertk-keyboard",
        "HYPERTK_KEYBOARD",
    ))
    .args(["wait", "300"])
    .args(steps)
    .args(["wait", "500"])
    .status()
    .expect("hypertk-keyboard");
    assert!(status.success(), "hypertk-keyboard: {status}");
}

/// Waits until the place of the row `id` stays the same for a while (a press on a page that still scrolls only
/// stops it), then for the page's transitions.
fn settle_row(id: &str) {
    let place = || {
        report_row(id)
            .and_then(|row| Rect::of(&row["rect"]))
            .map(|rect| rect.y)
    };
    let mut last = place();
    let mut steady = 0;
    while steady < 5 {
        sleep(Duration::from_millis(120));
        let now = place();
        if now == last {
            steady += 1;
        } else {
            steady = 0;
            last = now;
        }
    }
    sleep(Duration::from_millis(600));
}

/// Opens the row `id` of a designed page through the shell's IPC (it scrolls into view and is highlighted, as a search
/// hit is) and waits until the row is shown and still.
fn reveal(id: &str) {
    assert_eq!(settings("open", &[id]), "", "open {id}");
    assert!(
        wait_for(Duration::from_secs(20), || settings_support::window()
            .is_some()
            && report_row(id).is_some()),
        "the row {id} shows: {}",
        layout()
    );
    settle_row(id);
}

/// Shows the Advanced page filtered by `id` (a click into its filter field, which the layout report names, then the id
/// typed) and waits until the key's row is shown and still.
fn advanced_row(id: &str) {
    assert_eq!(settings("open", &["advanced"]), "", "open advanced");
    assert!(
        wait_for(Duration::from_secs(20), || layout()["page"] == "advanced"
            && layout()["rows"]
                .as_array()
                .is_some_and(|rows| !rows.is_empty())),
        "the Advanced page shows: {}",
        layout()
    );
    // The page's enter transition (about 350 ms) settles.
    sleep(Duration::from_millis(700));
    let filter = Rect::of(&layout()["filter"])
        .unwrap_or_else(|| panic!("the report has the page's filter field: {}", layout()));
    click_in_window(filter.centre());
    keyboard(&["key", "ctrl+a", "type", id]);
    assert!(
        wait_for(Duration::from_secs(10), || report_row(id).is_some()),
        "the filter shows the row of {id}: {}",
        layout()
    );
    settle_row(id);
}

/// Clicks the part `part` of the row `id` (its middle without a part) until `done` holds: at most three presses, each
/// followed by up to four seconds for its effect (a press while the page still settles is no click).
fn click_until(id: &str, part: Option<&str>, done: impl Fn() -> bool) -> bool {
    for attempt in 0..3 {
        let row =
            report_row(id).unwrap_or_else(|| panic!("the report has no row {id}: {}", layout()));
        let rect = match part {
            Some(part) => Rect::of(&row["parts"][part])
                .unwrap_or_else(|| panic!("the row {id} has no part {part}: {row}")),
            None => Rect::of(&row["rect"]).expect("the row's rectangle"),
        };
        click_in_window(rect.centre());
        if wait_for(Duration::from_secs(4), &done) {
            return true;
        }
        if attempt < 2 {
            eprintln!("the press on {id} had no effect, pressing again");
            settle_row(id);
        }
    }
    false
}

/// Replaces HyperWM's packaged defaults of the running rig with `text` and has HyperWM read its files again.
fn write_hyperwm_defaults(dir: &Path, text: &str) {
    common::write_atomic(&common::defaults_dir(dir).join("hyperwm.lua"), text);
    assert_eq!(common::hyperctl(&["reload"]).trim(), "ok");
}

/// The entries of HyperWM's workspace rules for workspace `name` in its provenance report.
fn workspace_rule_entries(name: &str) -> Vec<Value> {
    common::hyperwm_list_entries("workspace_rules")
        .into_iter()
        .filter(|entry| entry["identity"]["workspace"] == name)
        .collect()
}

/// The first line (1-based) of the top-level statement of `text` that holds `needle`: the line HyperWM reports for a
/// call (the line where it starts).
fn statement_line(text: &str, needle: &str) -> Option<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let at = lines.iter().position(|line| line.contains(needle))?;
    (0..=at)
        .rev()
        .find(|index| {
            let line = lines[*index];
            !line.starts_with([' ', '\t', '}']) && !line.is_empty() && !line.starts_with("--")
        })
        .map(|index| index + 1)
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_hyperwm_writes -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn values_are_written_where_they_are_set_inserted_into_the_main_file_and_reset() {
    let dir = common::test_dir("settings-e2e-values");
    let shell = start(&dir, "", &[(MODULE, MODULE_TEXT)]);
    let _close = CloseSettingsOnDrop;
    let main = common::hyperwm_config_path();
    let module = common::config_dir(&dir).join(MODULE);
    let defaults = common::defaults_dir(&dir).join("hyperwm.lua");
    write_hyperwm_defaults(&dir, DEFAULTS_TEXT);
    assert!(
        wait_for_origin(NUMLOCK, &defaults, &Value::Bool(true)),
        "HyperWM takes the option from its packaged defaults: {:?}",
        origin_of(NUMLOCK)
    );
    assert!(
        wait_for_origin(HIDE, &module, &Value::Bool(false)),
        "HyperWM takes the option from the module: {:?}",
        origin_of(HIDE)
    );

    // ---- A value set in a module is written there, in place.
    reveal(HIDE);
    assert_eq!(report_row(HIDE).expect("the row")["value"], "false");
    let main_before = text_of(&main);
    assert!(
        click_until(HIDE, None, || text_of(&module)
            .contains("hide_on_key_press = true, -- the module's own comment")),
        "the module's literal is replaced in place:\n{}",
        text_of(&module)
    );
    assert_eq!(
        text_of(&module),
        MODULE_TEXT.replace("hide_on_key_press = false", "hide_on_key_press = true"),
        "nothing else of the module changes"
    );
    assert_eq!(text_of(&main), main_before, "the main file is not touched");
    assert!(
        wait_for_origin(HIDE, &module, &Value::Bool(true)),
        "HyperWM reloads by itself and the module wins with the new value: {:?}",
        origin_of(HIDE)
    );
    assert_eq!(option_bool("cursor:hide_on_key_press"), Some(true));

    // ---- A value from the packaged defaults is inserted into the main file (the last top-level `hyperwm.config{...}`
    // call, the rig's own), and the defaults stay as they are.
    reveal(NUMLOCK);
    assert_eq!(report_row(NUMLOCK).expect("the row")["value"], "true");
    let calls = main_before.matches("hyperwm.config{").count();
    assert!(
        click_until(NUMLOCK, None, || text_of(&main)
            .contains("numlock_by_default = false")),
        "the value is inserted into the main file:\n{}",
        text_of(&main)
    );
    assert_eq!(
        text_of(&main).matches("hyperwm.config{").count(),
        calls,
        "the value goes into an existing call, no new one:\n{}",
        text_of(&main)
    );
    assert_eq!(
        text_of(&defaults),
        DEFAULTS_TEXT,
        "the defaults are not touched"
    );
    assert!(
        wait_for_origin(NUMLOCK, &main, &Value::Bool(false)),
        "the main file wins: {:?}",
        origin_of(NUMLOCK)
    );
    assert_eq!(option_bool("input:numlock_by_default"), Some(false));

    // ---- A reset removes the main file's field: the defaults' value applies again.
    advanced_row(NUMLOCK);
    assert!(
        click_until(NUMLOCK, Some("reset"), || !text_of(&main)
            .contains("numlock_by_default")),
        "the reset removes the field from the main file:\n{}",
        text_of(&main)
    );
    assert!(
        wait_for_origin(NUMLOCK, &defaults, &Value::Bool(true)),
        "the defaults win again: {:?}",
        origin_of(NUMLOCK)
    );
    assert_eq!(option_bool("input:numlock_by_default"), Some(true));

    // ---- A reset of the module's value removes its field and the comment on its line.
    advanced_row(HIDE);
    assert!(
        click_until(HIDE, Some("reset"), || !text_of(&module)
            .contains("hide_on_key_press")),
        "the reset removes the module's field:\n{}",
        text_of(&module)
    );
    assert!(
        !text_of(&module).contains("the module's own comment"),
        "the comment on the field's line goes with it:\n{}",
        text_of(&module)
    );
    assert!(
        wait_for(Duration::from_secs(10), || origin_of(HIDE).is_none()),
        "no file sets the option any more: {:?}",
        origin_of(HIDE)
    );
    assert_eq!(option_bool("cursor:hide_on_key_press"), Some(false));
    for file in [&main, &module, &defaults] {
        assert_eq!(
            errors_naming(file),
            Vec::<String>::new(),
            "HyperWM refused nothing"
        );
    }
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_hyperwm_writes -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_list_entry_of_the_defaults_is_removed_with_hyperwm_remove() {
    let dir = common::test_dir("settings-e2e-list");
    let shell = start(&dir, "", &[]);
    let _close = CloseSettingsOnDrop;
    let main = common::hyperwm_config_path();
    let defaults = common::defaults_dir(&dir).join("hyperwm.lua");
    write_hyperwm_defaults(&dir, DEFAULTS_TEXT);
    assert!(
        wait_for(Duration::from_secs(10), || workspace_rule_entries("7")
            .iter()
            .any(|entry| entry["origin"]["file"]
                .as_str()
                .is_some_and(|file| same_file(file, &defaults)))),
        "HyperWM takes the rule from its packaged defaults: {:?}",
        common::hyperwm_list_entries("workspace_rules")
    );
    advanced_row(WORKSPACE_RULES);
    assert!(
        wait_for(Duration::from_secs(5), || report_row(WORKSPACE_RULES)
            .is_some_and(
                |row| row["text"] == "1 entry" && Rect::of(&row["parts"]["remove0"]).is_some()
            )),
        "the list shows the defaults' entry with its remove button: {:?}",
        report_row(WORKSPACE_RULES)
    );
    let main_before = text_of(&main);
    assert!(
        click_until(WORKSPACE_RULES, Some("remove0"), || text_of(&main)
            .contains("hyperwm.remove(\"workspace_rules\"")),
        "the removal is appended to the main file:\n{}",
        text_of(&main)
    );
    // The main file gains exactly the removal by the entry's identity at its end.
    let main_after = text_of(&main);
    let added = main_after
        .strip_prefix(main_before.as_str())
        .unwrap_or_else(|| panic!("the main file only grows at its end:\n{main_after}"));
    let statement: String = added.split_whitespace().collect();
    assert_eq!(
        statement, "hyperwm.remove(\"workspace_rules\",{workspace=\"7\"})",
        "the removal names the list and the entry's identity: {added:?}"
    );
    assert_eq!(
        text_of(&defaults),
        DEFAULTS_TEXT,
        "the defaults are not touched"
    );
    assert!(
        wait_for(Duration::from_secs(10), || workspace_rule_entries("7")
            .is_empty()),
        "the entry is gone from HyperWM's provenance report: {:?}",
        common::hyperwm_list_entries("workspace_rules")
    );
    let rules = common::hyperctl_json(&["-j", "workspacerules"]);
    assert!(
        rules
            .as_array()
            .is_some_and(|rules| rules.iter().all(|rule| rule["workspaceString"] != "7")),
        "HyperWM has no rule for workspace 7 any more: {rules}"
    );
    assert!(
        wait_for(Duration::from_secs(5), || report_row(WORKSPACE_RULES)
            .is_some_and(|row| row["text"] == "0 entries")),
        "the row follows: {:?}",
        report_row(WORKSPACE_RULES)
    );
    assert_eq!(
        errors_naming(&main),
        Vec::<String>::new(),
        "HyperWM refused nothing"
    );
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_hyperwm_writes -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_value_hyperwm_refuses_is_reported_with_its_file_and_line() {
    const PROFILE: &str = "input.accel_profile";
    let dir = common::test_dir("settings-e2e-refused");
    let shell = start(&dir, "", &[]);
    let _close = CloseSettingsOnDrop;
    let main = common::hyperwm_config_path();
    // The pointer's acceleration profile is a free string to the settings application (HyperWM's choices end in a
    // prefix, `custom*`), and HyperWM refuses a word that is none of them.
    advanced_row(PROFILE);
    let field = Rect::of(&report_row(PROFILE).expect("the row")["parts"]["field"])
        .unwrap_or_else(|| panic!("the row has a text field: {:?}", report_row(PROFILE)));
    click_in_window(field.centre());
    keyboard(&["key", "ctrl+a", "type", "custo", "key", "Return"]);
    let mut snackbar = None;
    assert!(
        wait_for(Duration::from_secs(10), || {
            snackbar = layout()["snackbar"]
                .as_str()
                .filter(|text| text.starts_with("Not applied: "))
                .map(str::to_owned);
            snackbar.is_some()
        }),
        "the snackbar reports what HyperWM did not apply; the file:\n{}\nconfigerrors: {}\nlayout: {}",
        text_of(&main),
        common::hyperctl(&["configerrors"]),
        layout()
    );
    let snackbar = snackbar.expect("the snackbar's text");
    let text = text_of(&main);
    assert!(
        text.contains("accel_profile = \"custo\""),
        "the value is in the main file:\n{text}"
    );
    let line = statement_line(&text, "accel_profile").expect("the statement's line");
    let expected = format!(
        "{}:{line}: error setting 'input.accel_profile'",
        main.display()
    );
    let reported: Vec<String> = errors_naming(&main);
    assert!(
        reported.iter().any(
            |error| snackbar == format!("Not applied: {error}") && error.starts_with(&expected)
        ),
        "the snackbar {snackbar:?} is HyperWM's error of the written statement ({expected}...): {reported:?}"
    );
    // HyperWM keeps its value (the built-in one), and its report has no source of the option: the row shows the
    // built-in value.
    assert_ne!(
        option("input:accel_profile"),
        Value::String("custo".to_owned())
    );
    // A value HyperWM takes replaces the refused one in the file, and nothing is refused any more.
    advanced_row(PROFILE);
    let field =
        Rect::of(&report_row(PROFILE).expect("the row")["parts"]["field"]).expect("the field");
    click_in_window(field.centre());
    keyboard(&["key", "ctrl+a", "type", "flat", "key", "Return"]);
    assert!(
        wait_for(Duration::from_secs(10), || {
            let text = text_of(&main);
            text.contains("accel_profile = \"flat\"") && !text.contains("custo")
        }),
        "the new value replaces the refused one:\n{}",
        text_of(&main)
    );
    assert!(
        wait_for(Duration::from_secs(10), || errors_naming(&main).is_empty()
            && option("input:accel_profile")
                == Value::String("flat".to_owned())),
        "HyperWM takes it: {} ({:?})",
        option("input:accel_profile"),
        errors_naming(&main)
    );
    // A reset takes the value back out.
    assert!(
        wait_for(Duration::from_secs(5), || report_row(PROFILE)
            .is_some_and(|row| Rect::of(&row["parts"]["reset"]).is_some())),
        "the row is set now: {:?}",
        report_row(PROFILE)
    );
    assert!(
        click_until(PROFILE, Some("reset"), || !text_of(&main)
            .contains("accel_profile")),
        "the reset removes the value:\n{}",
        text_of(&main)
    );
    assert!(
        wait_for(Duration::from_secs(10), || errors_naming(&main).is_empty()
            && option("input:accel_profile")
                != Value::String("flat".to_owned())),
        "the built-in value applies again: {} ({:?})",
        option("input:accel_profile"),
        errors_naming(&main)
    );
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

/// A settings application started by the test, stopped on drop.
struct OwnSettings(Child);

impl Drop for OwnSettings {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_hyperwm_writes -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn hyperwm_rows_are_read_only_while_hyperwm_does_not_answer() {
    let dir = common::test_dir("settings-e2e-no-hyperwm");
    let shell = start(&dir, "", &[]);
    let main = common::hyperwm_config_path();
    // The settings application of the rig, on the shell's display and the test's settings files, but with a HyperWM
    // instance that does not exist: it finds no HyperWM to ask, as when none runs.
    let mut env = common::passed_env();
    env.retain(|(name, _)| name != "HYPERWM_INSTANCE_SIGNATURE");
    let app = OwnSettings(
        Command::new(common::settings_program())
            .arg(HIDE)
            .env_clear()
            .envs(env)
            .envs(settings_support::lua_env(&dir))
            .env("HYPERWM_INSTANCE_SIGNATURE", "no-such-instance")
            .env("HYPER_SHELL_DEV", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("hyper-settings starts"),
    );
    assert!(
        wait_for(Duration::from_secs(20), || settings_support::window()
            .is_some()
            && report_row(HIDE).is_some()),
        "the settings window shows the row: {}",
        layout()
    );
    settle_row(HIDE);
    let row = report_row(HIDE).expect("the row");
    assert_eq!(row["read_only"], true, "{row}");
    assert_eq!(row["reason"], "HyperWM is not running", "{row}");
    // A press on it changes nothing.
    let before = text_of(&main);
    click_in_window(Rect::of(&row["rect"]).expect("its rectangle").centre());
    sleep(Duration::from_secs(2));
    assert_eq!(text_of(&main), before, "nothing is written");
    assert_eq!(report_row(HIDE).expect("the row")["value"], "false");
    // The Advanced page shows HyperWM's keys read-only with the same reason.
    advanced_row(NUMLOCK);
    let row = report_row(NUMLOCK).expect("the row");
    assert_eq!(row["read_only"], true, "{row}");
    assert_eq!(row["reason"], "HyperWM is not running", "{row}");
    drop(app);
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_hyperwm_writes -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn without_autoreload_the_row_says_the_value_applies_at_the_next_reload() {
    let dir = common::test_dir("settings-e2e-no-autoreload");
    let shell = start(
        &dir,
        "hyperwm.config{ misc = { disable_autoreload = true } }",
        &[],
    );
    let _close = CloseSettingsOnDrop;
    let main = common::hyperwm_config_path();
    assert_eq!(
        common::hyperctl_json(&["-j", "configfiles"])["autoreload"],
        false,
        "HyperWM reports that it does not reload by itself"
    );
    reveal(HIDE);
    assert_eq!(report_row(HIDE).expect("the row")["value"], "false");
    let mut notice = false;
    assert!(
        click_until(HIDE, None, || text_of(&main)
            .contains("hide_on_key_press = true")),
        "the value is saved:\n{}",
        text_of(&main)
    );
    assert!(
        wait_for(Duration::from_secs(5), || {
            notice |= layout()["snackbar"] == "saved; applies at the next reload";
            report_row(HIDE).is_some_and(|row| {
                row["badge"] == "saved; applies at the next reload" && row["value"] == "true"
            })
        }),
        "the row says when the value applies: {:?}",
        report_row(HIDE)
    );
    assert!(notice, "the snackbar says it too");
    // HyperWM does not reload by itself.
    sleep(Duration::from_secs(2));
    assert_eq!(option_bool("cursor:hide_on_key_press"), Some(false));
    // A reload by hand applies it, and the badge goes.
    assert_eq!(common::hyperctl(&["reload"]).trim(), "ok");
    assert!(
        wait_for(Duration::from_secs(10), || option_bool(
            "cursor:hide_on_key_press"
        ) == Some(true)),
        "the reload applies the value"
    );
    assert!(
        wait_for(Duration::from_secs(5), || report_row(HIDE).is_some_and(
            |row| row["badge"].is_null() && row["value"] == "true"
        )),
        "the badge goes after the reload: {:?}",
        report_row(HIDE)
    );
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}
