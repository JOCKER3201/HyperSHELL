// hyper-shell, no QML counterpart: a private PipeWire daemon for the tools' rig test (docs/SHELL.md, "P2: tests",
// "Private PipeWire"): the installed `pipewire` binary started as HyperTK's docs/api/hypertk-pipewire.md section 7
// says, with that section's configuration (verified against PipeWire 1.6.12) and a second sink, so that the audio
// output's details list two devices; no device monitors, no session manager; the `default` metadata set by the test.
// The reference tools (`pw-dump`, `pw-metadata`, `pw-cli`) run with `env_clear`, `PATH` and `PIPEWIRE_REMOTE`, bounded
// by the test (killed by their PID after 10 s).
//
// Owner: p2-tiles-tools.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use hypertk::core::testing::ShortTempDir;
use serde_json::Value;

/// The daemon's configuration: hypertk-pipewire.md section 7's, with `test-sink-2` added.
const CONFIG: &str = r#"context.properties = {
    core.daemon = true
    core.name = pipewire-0
}
context.spa-libs = {
    audio.convert.* = audioconvert/libspa-audioconvert
    support.*       = support/libspa-support
}
context.modules = [
    { name = libpipewire-module-protocol-native }
    { name = libpipewire-module-access args = { access.socket = { pipewire-0 = "unrestricted", pipewire-0-manager = "unrestricted" } } }
    { name = libpipewire-module-metadata }
    { name = libpipewire-module-adapter }
    { name = libpipewire-module-link-factory }
]
context.objects = [
    { factory = metadata args = { metadata.name = default } }
    { factory = adapter args = { factory.name = support.null-audio-sink node.name = "test-sink" node.description = "Test Sink" media.class = "Audio/Sink" audio.position = [ FL FR ] adapter.auto-port-config = { mode = dsp monitor = false position = preserve } } }
    { factory = adapter args = { factory.name = support.null-audio-sink node.name = "test-sink-2" node.description = "Second Sink" media.class = "Audio/Sink" audio.position = [ FL FR ] adapter.auto-port-config = { mode = dsp monitor = false position = preserve } } }
    { factory = adapter args = { factory.name = support.null-audio-sink node.name = "test-source" node.description = "Test Source" media.class = "Audio/Source" audio.position = [ FL FR ] adapter.auto-port-config = { mode = dsp monitor = true position = preserve } } }
]
"#;

/// A program in `PATH`.
pub fn in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

/// The daemon, stopped by its PID when dropped.
pub struct PrivatePipewire {
    child: Child,
    runtime: ShortTempDir,
}

impl PrivatePipewire {
    /// Starts the daemon (configuration under `dir`); `None` without `pipewire` in `PATH`.
    pub fn start(dir: &Path) -> Option<PrivatePipewire> {
        let program = in_path("pipewire")?;
        let runtime = ShortTempDir::new("tlspw").expect("a short runtime directory");
        let config = dir.join("pipewire-config");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("pw.conf"), CONFIG).unwrap();
        let log = std::fs::File::create(dir.join("pipewire.log")).unwrap();
        let child = Command::new(program)
            .args(["-c", "pw.conf"])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("XDG_RUNTIME_DIR", runtime.path())
            .env("PIPEWIRE_RUNTIME_DIR", runtime.path())
            .env("PIPEWIRE_CONFIG_DIR", &config)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .expect("pipewire starts");
        let daemon = PrivatePipewire { child, runtime };
        let socket = daemon.remote();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !Path::new(&socket).exists() {
            assert!(Instant::now() < deadline, "pipewire made no socket");
            std::thread::sleep(Duration::from_millis(50));
        }
        // The objects exist once the tools list them.
        let deadline = Instant::now() + Duration::from_secs(10);
        while daemon.node_id("test-source").is_none() {
            assert!(Instant::now() < deadline, "pipewire's nodes did not appear");
            std::thread::sleep(Duration::from_millis(100));
        }
        Some(daemon)
    }

    /// `PIPEWIRE_REMOTE` of the code under test: the daemon's socket (an absolute path).
    pub fn remote(&self) -> String {
        self.runtime.path().join("pipewire-0").display().to_string()
    }

    /// A reference tool with `args`: (exit status, stdout); killed by its PID after 10 s.
    pub fn tool(&self, name: &str, args: &[&str]) -> (i32, String) {
        let program = in_path(name).unwrap_or_else(|| PathBuf::from(name));
        let mut child = Command::new(program)
            .args(args)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("PIPEWIRE_REMOTE", self.remote())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let mut stdout = child.stdout.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = std::io::Read::read_to_string(&mut stdout, &mut text);
            text
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status.code().unwrap_or(-1);
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                break -1;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        (status, reader.join().unwrap_or_default())
    }

    /// `pw-dump`'s objects.
    pub fn dump(&self) -> Vec<Value> {
        let (_, text) = self.tool("pw-dump", &[]);
        serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|value| value.as_array().cloned())
            .unwrap_or_default()
    }

    /// The global id of the node `name`.
    pub fn node_id(&self, name: &str) -> Option<u64> {
        self.dump().iter().find_map(|object| {
            (object["info"]["props"]["node.name"].as_str() == Some(name))
                .then(|| object["id"].as_u64())?
        })
    }

    /// A node's `Props` `channelVolumes` (linear) and `mute`, as pw-dump shows them.
    pub fn volumes(&self, name: &str) -> Option<(Vec<f64>, bool)> {
        self.dump().iter().find_map(|object| {
            if object["info"]["props"]["node.name"].as_str() != Some(name) {
                return None;
            }
            let props = object["info"]["params"]["Props"]
                .as_array()?
                .first()?
                .clone();
            let volumes = props["channelVolumes"]
                .as_array()?
                .iter()
                .filter_map(Value::as_f64)
                .collect();
            Some((volumes, props["mute"].as_bool().unwrap_or(false)))
        })
    }

    /// A key of the `default` metadata (pw-dump's value, e.g. `{"name": "test-sink"}`).
    pub fn default_metadata(&self, key: &str) -> Option<Value> {
        self.dump().iter().find_map(|object| {
            if object["props"]["metadata.name"].as_str() != Some("default") {
                return None;
            }
            object["metadata"]
                .as_array()?
                .iter()
                .find(|entry| entry["key"].as_str() == Some(key))
                .map(|entry| entry["value"].clone())
        })
    }

    /// `pw-metadata -n default 0 KEY '{"name": "NODE"}' Spa:String:JSON`.
    pub fn set_default(&self, key: &str, node: &str) {
        let value = format!(r#"{{ "name": "{node}" }}"#);
        let (code, _) = self.tool(
            "pw-metadata",
            &["-n", "default", "0", key, &value, "Spa:String:JSON"],
        );
        assert_eq!(code, 0, "pw-metadata {key}");
    }

    /// `pw-cli set-param NODE Props '{ channelVolumes: [v, v] }'` (linear volumes).
    pub fn set_volume(&self, node: &str, linear: f64) {
        let id = self.node_id(node).expect("the node").to_string();
        let props = format!("{{ channelVolumes: [ {linear}, {linear} ] }}");
        let (code, _) = self.tool("pw-cli", &["set-param", &id, "Props", &props]);
        assert_eq!(code, 0, "pw-cli set-param {node}");
    }
}

impl Drop for PrivatePipewire {
    fn drop(&mut self) {
        // SIGTERM to the daemon this test started, by its PID; SIGKILL when it is still there 5 s later; reaped.
        if let Some(pid) = rustix::process::Pid::from_raw(self.child.id() as i32) {
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
