// hyper-shell, no QML counterpart: a private PipeWire daemon for p2-osd-power-tray-dialogs' rig tests (the OSD on a
// volume change), a copy of p2-core's tests/p2_core_support/pipewire.rs start code (docs/SHELL.md section 34: files
// are not shared between owners): the installed `pipewire` started as HyperTK's docs/api/hypertk-pipewire.md section 7
// says, with that section's configuration (verified against PipeWire 1.6.12): `module-access` with both sockets
// `unrestricted`, the adapter's `adapter.auto-port-config`, the `default` metadata object, the null nodes `test-sink`
// and `test-source`; no device monitors, no session manager; a cleared environment with only `PATH`,
// `XDG_RUNTIME_DIR` and `PIPEWIRE_RUNTIME_DIR` (a short private directory) and `PIPEWIRE_CONFIG_DIR`; stopped by its
// PID. The system's own tools (`pw-dump`, `pw-metadata`, `pw-cli`) read and write it as the independent party, with
// `PIPEWIRE_REMOTE` naming its socket.
//
// Owner: p2-osd-power-tray-dialogs.

#![allow(
    dead_code,
    reason = "shared by tests/rig_osd_power_tray.rs and tests/rig_dialogs.rs, each of which uses a part"
)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use hypertk::core::testing::ShortTempDir;

/// The objects of the daemon (section 7's, without the recorder).
pub const OBJECTS: &str = r#"
    { factory = metadata args = { metadata.name = default } }
    { factory = adapter args = { factory.name = support.null-audio-sink node.name = "test-sink" node.description = "Test Sink" media.class = "Audio/Sink" audio.position = [ FL FR ] adapter.auto-port-config = { mode = dsp monitor = false position = preserve } } }
    { factory = adapter args = { factory.name = support.null-audio-sink node.name = "test-source" node.description = "Test Source" media.class = "Audio/Source" audio.position = [ FL FR ] adapter.auto-port-config = { mode = dsp monitor = true position = preserve } } }
"#;

const CONFIG_HEAD: &str = r#"
context.properties = {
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
"#;

/// How long a tool may run before it is killed by its PID.
const TOOL_TIMEOUT: Duration = Duration::from_secs(10);

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

fn search_path() -> OsString {
    std::env::var_os("PATH").unwrap_or_else(|| OsString::from("/usr/bin:/bin"))
}

/// A running private daemon, stopped (by its PID) and its directory removed on drop.
pub struct Daemon {
    runtime: ShortTempDir,
    child: Option<Child>,
}

impl Daemon {
    /// Starts a daemon whose configuration goes to `config_dir`; `None` (and "skipped" printed) when `pipewire` or
    /// one of the tools is not installed.
    pub fn start(config_dir: &Path) -> Option<Daemon> {
        for program in ["pipewire", "pw-dump", "pw-metadata", "pw-cli"] {
            if find_in_path(program).is_none() {
                println!("skipped: {program} is not installed");
                return None;
            }
        }
        let runtime = ShortTempDir::new("osdpw").expect("a runtime directory");
        std::fs::create_dir_all(config_dir).expect("the configuration directory");
        std::fs::write(
            config_dir.join("pw.conf"),
            format!("{CONFIG_HEAD}context.objects = [\n{OBJECTS}\n]\n"),
        )
        .expect("the configuration");
        let log = std::fs::File::create(config_dir.join("daemon.log")).expect("the daemon's log");
        let mut command = Command::new("pipewire");
        command
            .args(["-c", "pw.conf"])
            .env_clear()
            .env("PATH", search_path())
            .env("XDG_RUNTIME_DIR", runtime.path())
            .env("PIPEWIRE_RUNTIME_DIR", runtime.path())
            .env("PIPEWIRE_CONFIG_DIR", config_dir)
            .current_dir(runtime.path())
            .stdin(Stdio::null())
            .stdout(log.try_clone().expect("the daemon's log"))
            .stderr(log);
        hypertk::core::reset_mask_in_child(&mut command);
        let child = command.spawn().expect("pipewire starts");
        let daemon = Daemon {
            runtime,
            child: Some(child),
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while !daemon.socket().exists() {
            assert!(Instant::now() < deadline, "the daemon made no socket");
            std::thread::sleep(Duration::from_millis(10));
        }
        Some(daemon)
    }

    /// The daemon's socket (`PIPEWIRE_REMOTE` of the code under test: an absolute path, tried alone).
    pub fn socket(&self) -> PathBuf {
        self.runtime.path().join("pipewire-0")
    }

    /// Runs a tool against the daemon (cleared environment, `PATH` and `PIPEWIRE_REMOTE`), killed by its PID after
    /// `TOOL_TIMEOUT`.
    pub fn tool(&self, program: &str, args: &[&str]) -> Output {
        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .env("PATH", search_path())
            .env("PIPEWIRE_REMOTE", self.socket())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hypertk::core::reset_mask_in_child(&mut command);
        let mut child = command.spawn().expect("the tool starts");
        let deadline = Instant::now() + TOOL_TIMEOUT;
        loop {
            if child.try_wait().expect("the tool's state").is_some() {
                return child.wait_with_output().expect("the tool's output");
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                return child.wait_with_output().expect("the tool's output");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// `pw-dump`'s objects.
    pub fn dump(&self) -> Vec<serde_json::Value> {
        let output = self.tool("pw-dump", &[]);
        serde_json::from_slice(&output.stdout).unwrap_or_default()
    }

    /// The `Props` param of a node by `node.name`, as `pw-dump` shows it.
    pub fn props(&self, node_name: &str) -> Option<serde_json::Value> {
        self.dump().into_iter().find_map(|object| {
            let info = object.get("info")?;
            (info.pointer("/props/node.name")?.as_str()? == node_name)
                .then(|| info.pointer("/params/Props/0").cloned())
                .flatten()
        })
    }

    /// The global id of a node by `node.name`.
    pub fn node_id(&self, node_name: &str) -> Option<u64> {
        self.dump().into_iter().find_map(|object| {
            let props = object.pointer("/info/props")?;
            (props.get("node.name")?.as_str()? == node_name).then(|| object.get("id")?.as_u64())?
        })
    }

    /// `pw-metadata -n default`'s text.
    pub fn metadata(&self) -> String {
        String::from_utf8_lossy(&self.tool("pw-metadata", &["-n", "default"]).stdout).into_owned()
    }

    /// Sets a key of the `default` metadata on subject 0 (`pw-metadata -n default 0 KEY VALUE Spa:String:JSON`).
    pub fn set_metadata(&self, key: &str, value: &str) {
        let output = self.tool(
            "pw-metadata",
            &["-n", "default", "0", key, value, "Spa:String:JSON"],
        );
        assert!(
            output.status.success(),
            "pw-metadata: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
