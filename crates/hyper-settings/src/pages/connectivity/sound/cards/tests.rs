// hyper-shell, no QML counterpart: tests of the sound card profiles (docs/SETTINGS.md section 5.4): the parser reads the
// JSON `pw-dump` prints for a `PipeWire:Interface:Device` (pw-dump(1); the keys `info.props`, `info.params.EnumProfile`
// and `info.params.Profile` as PipeWire's device objects have them), and the tools are run by their documented
// command lines: `pw-dump ID`, `wpctl set-profile ID INDEX` (wpctl(1)).
//
// Owner: settings-connectivity.

use super::*;
use crate::pages::connectivity::test_support::{DirectRunner, event_loop, write_script};

/// An analogue card with three profiles (one unplugged) and a Bluetooth headset, among other objects.
pub(crate) const DUMP: &str = r#"[
  { "id": 31, "type": "PipeWire:Interface:Core", "info": { "props": {} } },
  { "id": 49, "type": "PipeWire:Interface:Device", "version": 3,
    "info": {
      "props": { "device.name": "alsa_card.pci-0000_00_1f.3", "device.description": "Built-in Audio",
                 "media.class": "Audio/Device" },
      "params": {
        "EnumProfile": [
          { "index": 0, "name": "off", "description": "Off", "priority": 0, "available": "yes", "classes": [] },
          { "index": 1, "name": "output:analog-stereo", "description": "Analog Stereo Output", "priority": 6500, "available": "yes", "classes": [] },
          { "index": 2, "name": "output:hdmi-stereo", "description": "Digital Stereo (HDMI) Output", "priority": 5900, "available": "no", "classes": [] },
          { "index": 3, "name": "output:analog-stereo+input:analog-stereo", "description": "Analog Stereo Duplex", "priority": 6565, "available": "unknown", "classes": [] }
        ],
        "Profile": [ { "index": 1, "name": "output:analog-stereo", "description": "Analog Stereo Output", "save": false } ]
      } } },
  { "id": 62, "type": "PipeWire:Interface:Device", "version": 3,
    "info": {
      "props": { "device.name": "bluez_card.00_11_22_33_44_55", "device.description": "Headset",
                 "api.bluez5.address": "00:11:22:33:44:55" },
      "params": {
        "EnumProfile": [
          { "index": 0, "name": "off", "description": "Off", "available": "yes" },
          { "index": 1, "name": "a2dp-sink", "description": "High Fidelity Playback (A2DP Sink)", "available": "yes" },
          { "index": 2, "name": "headset-head-unit", "description": "Headset Head Unit (HSP/HFP)", "available": "yes" }
        ],
        "Profile": [ { "index": 2, "name": "headset-head-unit", "description": "Headset Head Unit (HSP/HFP)" } ]
      } } },
  { "id": 70, "type": "PipeWire:Interface:Device", "info": { "props": {}, "params": {} } }
]"#;

#[test]
fn the_cards_of_a_dump_have_their_profiles_and_the_current_one() {
    let cards = parse_cards(DUMP);
    let ids: Vec<_> = cards.iter().map(|card| card.id).collect();
    assert_eq!(ids, [49, 62], "a device without profiles is no card");
    let analog = &cards[0];
    assert_eq!(analog.label, "Built-in Audio");
    assert_eq!(analog.current, Some(1));
    assert_eq!(analog.profiles.len(), 4);
    assert_eq!(analog.profiles[1].description, "Analog Stereo Output");
    assert!(!analog.profiles[2].available, "available: no");
    assert!(analog.profiles[3].available, "unknown counts as usable");
    assert_eq!(analog.bluetooth_address, None);
    assert_eq!(
        cards[1].bluetooth_address.as_deref(),
        Some("00:11:22:33:44:55")
    );
    assert_eq!(cards[1].current, Some(2));
}

#[test]
fn the_choices_leave_out_unplugged_profiles_and_find_the_current_one() {
    let card = &parse_cards(DUMP)[0];
    let names: Vec<_> = card.choices().iter().map(|p| p.index).collect();
    assert_eq!(names, [0, 1, 3]);
    assert_eq!(card.current_choice(), Some(1));
    // An unplugged profile that is the current one stays in the list.
    let mut stuck = card.clone();
    stuck.current = Some(2);
    assert!(stuck.choices().iter().any(|p| p.index == 2));
    assert_eq!(stuck.current_choice(), Some(2));
}

#[test]
fn garbage_and_other_json_are_no_cards() {
    assert!(parse_cards("").is_empty());
    assert!(parse_cards("not json").is_empty());
    assert!(parse_cards("{}").is_empty());
    assert!(parse_cards("[]").is_empty());
}

#[test]
fn a_card_is_read_by_its_id_and_a_profile_set_by_its_index() {
    let event_loop = event_loop();
    let dir = crate::testing::tmp_dir("cards-tools");
    let bin = dir.join("bin");
    // The stand-ins log their command line and print what the real tools print.
    write_script(
        &bin,
        "pw-dump",
        &format!("echo \"pw-dump $@\" >> \"$(dirname \"$0\")/log\"\ncat <<'EOT'\n{DUMP}\nEOT"),
    );
    write_script(
        &bin,
        "wpctl",
        r#"echo "wpctl $@" >> "$(dirname "$0")/log"; [ "$3" = 9 ] && { echo "Profile index out of range" >&2; exit 1; }; exit 0"#,
    );
    let tools = CardTools {
        pw_dump: bin.join("pw-dump").display().to_string(),
        wpctl: bin.join("wpctl").display().to_string(),
        env: Vec::new(),
    };
    let runner = DirectRunner::new();
    let cards = event_loop
        .block_on(read_cards(&*runner, &tools, Some(49)))
        .unwrap()
        .unwrap();
    assert_eq!(cards.iter().map(|c| c.id).collect::<Vec<_>>(), [49, 62]);
    event_loop
        .block_on(set_profile(&*runner, &tools, 49, 3))
        .unwrap()
        .unwrap();
    let log = std::fs::read_to_string(bin.join("log")).unwrap();
    assert_eq!(log, "pw-dump 49\nwpctl set-profile 49 3\n");
    let error = event_loop
        .block_on(set_profile(&*runner, &tools, 49, 9))
        .unwrap()
        .unwrap_err();
    assert_eq!(error, "Profile index out of range");
    // A missing tool is said by name.
    let missing = CardTools {
        pw_dump: bin.join("nonexistent").display().to_string(),
        wpctl: bin.join("nonexistent").display().to_string(),
        env: Vec::new(),
    };
    assert_eq!(
        event_loop
            .block_on(read_cards(&*runner, &missing, None))
            .unwrap()
            .unwrap_err(),
        "pw-dump is not installed"
    );
}

#[test]
fn the_tools_find_the_daemon_where_the_pages_own_connection_does() {
    let dir = crate::testing::tmp_dir("cards-env");
    let mut config = crate::services::ServiceConfig::headless(&dir);
    // The headless configuration names a PipeWire remote and a runtime directory.
    let tools = CardTools::for_config(&config);
    let remote = config.pipewire.remote.clone().expect("a remote");
    assert!(tools.env.contains(&("PIPEWIRE_REMOTE".to_owned(), remote)));
    assert!(tools.env.iter().any(|(key, _)| key == "XDG_RUNTIME_DIR"));
    // Without either, nothing is passed on.
    config.pipewire.remote = None;
    config.runtime_dir = None;
    assert!(CardTools::for_config(&config).env.is_empty());
    // And the environment reaches the program (the hub runs programs with a cleared one).
    let bin = dir.join("bin");
    write_script(
        &bin,
        "pw-dump",
        r#"echo "$PIPEWIRE_REMOTE" > "$(dirname "$0")/remote"; echo '[]'"#,
    );
    let event_loop = event_loop();
    let tools = CardTools {
        pw_dump: bin.join("pw-dump").display().to_string(),
        wpctl: String::new(),
        env: vec![("PIPEWIRE_REMOTE".to_owned(), "/private/socket".to_owned())],
    };
    let runner = DirectRunner::new();
    event_loop
        .block_on(read_cards(&*runner, &tools, None))
        .unwrap()
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(bin.join("remote")).unwrap().trim(),
        "/private/socket"
    );
}

// ---- the real tool against a real daemon ----------------------------------------------------------------------------

use crate::pages::connectivity::fake_pipewire::Daemon;

#[test]
fn the_real_pw_dump_of_a_real_daemon_is_the_envelope_the_parser_reads() {
    // The installed `pw-dump` against a private PipeWire daemon (the same program the page runs against the user's):
    // an array of objects with PipeWire's interface names as `type`, one object by `pw-dump ID`. The daemon of the
    // tests has no sound card (no hardware, no session manager), so no Device with `EnumProfile` can be made here: what
    // this checks is that the page's way of calling the tool and reading its answer matches the tool's.
    let dir = crate::testing::tmp_dir("cards-real");
    let Some(daemon) = Daemon::start(&dir.join("pw")) else {
        return;
    };
    let objects = daemon.dump();
    assert!(!objects.is_empty(), "pw-dump printed objects");
    for object in &objects {
        let kind = object["type"].as_str().expect("every object has a type");
        assert!(
            kind.starts_with("PipeWire:Interface:"),
            "the type names an interface as {DEVICE_TYPE} does: {kind}"
        );
        assert!(object["id"].is_u64());
    }
    let types: Vec<&str> = objects
        .iter()
        .filter_map(|object| object["type"].as_str())
        .collect();
    assert!(types.contains(&"PipeWire:Interface:Core"));
    assert!(types.contains(&"PipeWire:Interface:Node"));
    // The page's call (`pw-dump ID`, here a node's id) gets one object and the parser finds no card in it.
    let sink = daemon.node_id("test-sink").expect("the test sink's id");
    let tools = CardTools {
        env: vec![(
            "PIPEWIRE_REMOTE".to_owned(),
            daemon.socket().display().to_string(),
        )],
        ..CardTools::default()
    };
    let runner = DirectRunner::new();
    let event_loop = event_loop();
    let cards = event_loop
        .block_on(read_cards(
            &*runner,
            &tools,
            Some(u32::try_from(sink).unwrap()),
        ))
        .expect("the loop");
    assert_eq!(cards, Ok(Vec::new()));
    // The whole dump parses too, with the same answer.
    let all = event_loop
        .block_on(read_cards(&*runner, &tools, None))
        .expect("the loop");
    assert_eq!(all, Ok(Vec::new()));
    // The command line is the documented one: the tool took the id.
    assert_eq!(
        runner.log.borrow().first().map(String::as_str),
        Some(format!("pw-dump {sink}").as_str())
    );
}
