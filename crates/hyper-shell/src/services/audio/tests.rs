// hyper-shell, no QML counterpart: the tests of the Audio adapter: headless requests, and against a private PipeWire
// daemon (tests/p2_core_support/pipewire.rs, docs/SHELL.md section 34). Expected values come from the daemon through
// its own tools (`pw-dump`'s `Props`, `pw-metadata`) and hypertk-pipewire's cubic rule (its contract: the shown volume
// is the cube root of the linear `channelVolumes`), never from the adapter.

use std::time::Duration;

use hypertk_pipewire::ConnectOptions;

use super::*;
use crate::core::nm_connections::test_support::{event_loop, run_until, test_dir};

#[path = "../../../tests/p2_core_support/pipewire.rs"]
mod pipewire;

#[test]
fn a_headless_adapter_records_its_requests() {
    let audio = Audio::headless();
    audio.set_volume(42, 0.5);
    audio.set_muted(42, true);
    audio.set_default_sink(42);
    audio.set_default_source(43);
    assert_eq!(
        audio.recorded(),
        [
            "volume 42 0.5",
            "mute 42 true",
            "default-sink 42",
            "default-source 43"
        ]
    );
    assert!(audio.recorded().is_empty());
}

fn channel_volumes(props: &serde_json::Value) -> Vec<f64> {
    props
        .get("channelVolumes")
        .and_then(serde_json::Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(serde_json::Value::as_f64)
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn the_default_sink_its_volume_and_mute_follow_pipewire_both_ways() {
    let dir = test_dir("audio");
    let Some(daemon) = pipewire::Daemon::start(&dir.join("pw")) else {
        return;
    };
    let event_loop = event_loop();
    let audio = Audio::connect_with(ConnectOptions {
        remote: Some(daemon.socket().display().to_string()),
        ..ConnectOptions::default()
    });
    run_until(&event_loop, Duration::from_secs(20), "the nodes", || {
        audio.available.get() && audio.nodes.get().iter().filter(|node| node.ready).count() >= 2
    });
    let nodes = audio.nodes.get();
    let sink = nodes
        .iter()
        .find(|node| node.name == "test-sink")
        .expect("the sink")
        .clone();
    let source = nodes
        .iter()
        .find(|node| node.name == "test-source")
        .expect("the source")
        .clone();
    assert_eq!(sink.description, "Test Sink");
    assert!(sink.is_sink && !sink.is_stream && sink.has_audio);
    assert!(!source.is_sink && !source.is_stream);
    assert_eq!(
        u64::from(sink.id),
        daemon.node_id("test-sink").expect("pw-dump's sink")
    );
    // pw-dump: channelVolumes [1.0, 1.0] → the cube root's mean 1.0; not muted.
    assert_eq!(
        channel_volumes(&daemon.props("test-sink").unwrap()),
        [1.0, 1.0]
    );
    assert!((sink.volume - 1.0).abs() < 1e-6);
    assert!(!sink.muted);
    // No session manager: the default comes from the metadata the test writes.
    assert_eq!(audio.default_sink.get(), None);
    daemon.set_metadata("default.audio.sink", r#"{"name":"test-sink"}"#);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the default sink",
        || {
            audio
                .default_sink
                .get()
                .is_some_and(|node| node.name == "test-sink")
        },
    );
    // Ours to PipeWire: 0.5 shown is 0.125 linear.
    audio.set_volume(sink.id, 0.5);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the new volume",
        || {
            audio
                .default_sink
                .get()
                .is_some_and(|node| (node.volume - 0.5).abs() < 1e-4)
        },
    );
    let volumes = channel_volumes(&daemon.props("test-sink").unwrap());
    assert_eq!(volumes.len(), 2);
    assert!(
        volumes.iter().all(|volume| (volume - 0.125).abs() < 1e-4),
        "{volumes:?}"
    );
    audio.set_muted(sink.id, true);
    run_until(&event_loop, Duration::from_secs(10), "the mute", || {
        audio.default_sink.get().is_some_and(|node| node.muted)
    });
    assert_eq!(
        daemon.props("test-sink").unwrap().get("mute"),
        Some(&serde_json::json!(true))
    );
    // PipeWire to ours: another client unmutes it.
    let output = daemon.tool(
        "pw-cli",
        &[
            "set-param",
            &sink.id.to_string(),
            "Props",
            "{ mute: false }",
        ],
    );
    assert!(
        output.status.success(),
        "pw-cli: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    run_until(&event_loop, Duration::from_secs(10), "the unmute", || {
        audio.default_sink.get().is_some_and(|node| !node.muted)
    });
    // `preferredDefaultAudioSink = node`: the configured default in the metadata.
    audio.set_default_sink(sink.id);
    audio.set_default_source(source.id);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the configured defaults",
        || {
            let metadata = daemon.metadata();
            metadata.contains("default.configured.audio.sink")
                && metadata.contains("default.configured.audio.source")
        },
    );
    let metadata = daemon.metadata();
    assert!(metadata.contains(r#"{"name":"test-sink"}"#), "{metadata}");
    assert!(metadata.contains(r#"{"name":"test-source"}"#), "{metadata}");
    // The daemon goes away: no nodes, not available.
    drop(daemon);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the disconnect",
        || !audio.available.get(),
    );
    assert!(audio.nodes.get().is_empty());
    assert_eq!(audio.default_sink.get(), None);
    assert!(audio.recorded().is_empty());
}
