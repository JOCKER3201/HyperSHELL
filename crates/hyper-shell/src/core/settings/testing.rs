// hyper-shell, no QML counterpart: what the unit tests of the settings (and of the files that build on them) share: a
// private D-Bus with hypertk-dconf's service on a thread, dconf clients on it, and a directory of the test under the
// target directory (cargo gives unit tests no CARGO_TARGET_TMPDIR; docs/SHELL.md, "Tests").

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hypertk::core::testing::ShortTempDir;
use hypertk::dconf::{Bus, Client, ClientOptions, DconfPaths, Profile};
use hypertk::gvariant::ToVariant;

/// A directory of a test: `<target>/tmp/hyper-shell/<name>`, made empty at the start and removed on drop.
pub(crate) struct TestDir(PathBuf);

impl TestDir {
    pub(crate) fn new(name: &str) -> TestDir {
        // A relative CARGO_TARGET_DIR is relative to the workspace root, not to the test's working directory.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = option_env!("CARGO_TARGET_DIR")
            .map_or_else(|| root.join("target"), |dir| root.join(dir));
        let dir = target
            .join("tmp")
            .join("hyper-shell")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the test's directory");
        TestDir(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `dbus-daemon` in `PATH`.
pub(crate) fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

/// A private session bus with hypertk-dconf's service, the user database in the test's directory. The service stops
/// and the bus is killed on drop.
pub(crate) struct PrivateDconf {
    pub(crate) paths: DconfPaths,
    pub(crate) address: String,
    stop: Arc<AtomicBool>,
    service: Option<JoinHandle<std::io::Result<()>>>,
    bus: Child,
    _runtime: ShortTempDir,
}

impl PrivateDconf {
    /// `None` (the test prints "skipped") without `dbus-daemon`.
    pub(crate) fn start(dir: &Path) -> Option<PrivateDconf> {
        let dbus_daemon = which("dbus-daemon")?;
        let runtime = ShortTempDir::new("hsdconf").expect("a runtime directory");
        let config = dir.join("session.conf");
        std::fs::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path={}</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#,
                runtime.path().join("bus").display()
            ),
        )
        .expect("the bus configuration");
        let mut bus = Command::new(dbus_daemon)
            .arg(format!("--config-file={}", config.display()))
            .arg("--nofork")
            .arg("--print-address=1")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("dbus-daemon starts");
        let mut line = String::new();
        BufReader::new(bus.stdout.take().expect("the bus's stdout"))
            .read_line(&mut line)
            .expect("the bus's address");
        let address = line.trim().to_owned();
        assert!(!address.is_empty(), "dbus-daemon printed no address");
        let paths = DconfPaths {
            config_home: dir.join("config"),
            runtime_dir: runtime.path().to_owned(),
            sysconf_dir: dir.join("etc"),
            data_dirs: vec![dir.join("share")],
        };
        std::fs::create_dir_all(&paths.config_home).expect("the config home");
        let stop = Arc::new(AtomicBool::new(false));
        let service = {
            let (paths, address, stop) = (paths.clone(), address.clone(), stop.clone());
            std::thread::spawn(move || {
                hypertk::dconf::service::run(
                    hypertk::dconf::service::ServiceOptions {
                        paths,
                        bus: Bus::Address(address),
                    },
                    Some(stop),
                )
            })
        };
        let dconf = PrivateDconf {
            paths,
            address,
            stop,
            service: Some(service),
            bus,
            _runtime: runtime,
        };
        dconf.wait_for_service();
        Some(dconf)
    }

    /// A client of the private bus and database.
    pub(crate) fn client(&self) -> Rc<Client> {
        Rc::new(
            Client::new(ClientOptions {
                profile: Some(Profile::default_profile()),
                paths: Some(self.paths.clone()),
                bus: Bus::Address(self.address.clone()),
            })
            .expect("a dconf client"),
        )
    }

    /// Until the service writes the database: a fresh client reads a probe back from the file.
    fn wait_for_service(&self) {
        let ours = self.client();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            ours.write("/org/hyperde/test-probe", Some(true.to_variant()))
                .expect("a probe write");
            let _ = ours.sync();
            let written = self
                .client()
                .read("/org/hyperde/test-probe")
                .and_then(|value| value.as_bool())
                == Some(true);
            if written {
                break;
            }
            assert!(Instant::now() < deadline, "the dconf service did not start");
            std::thread::sleep(Duration::from_millis(20));
        }
        // The probe is not one of the schema's keys; reset it so that nothing else sees it.
        ours.write("/org/hyperde/test-probe", None)
            .expect("a reset");
        let _ = ours.sync();
    }
}

impl Drop for PrivateDconf {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.bus.kill();
        let _ = self.bus.wait();
        if let Some(service) = self.service.take() {
            let _ = service.join();
        }
    }
}
