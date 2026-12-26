// hyper-shell, no QML counterpart: the tests of the PAM adapter: the headless backend, and the binding to
// hypertk-svc-pam with HyperTK's fake libpam (built here with the toolchain's rustc exactly as
// docs/api/hypertk-svc-pam.md section 5 gives the command, variant `full`) and scripts written by the tests. Expected
// values from the scripts, the fake's transcript format (`answer <index> match|mismatch`) and PamAuthenticator.qml's
// reading of the outcomes (docs/SHELL-P4.md section 7), never from the adapter. Only made-up passwords.

use std::cell::RefCell;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::*;
use crate::core::nm_connections::test_support::{event_loop, run_for, run_until, test_dir};

#[test]
fn a_headless_adapter_records_without_answers() {
    let pam = Pam::headless();
    let start = PamStart {
        config_directory: PathBuf::from("/etc/pam.d"),
        service: "hyper-shell".to_owned(),
    };
    assert!(pam.start(&start));
    assert!(pam.active.get());
    pam.feed_message(PamMessage {
        text: "Password: ".to_owned(),
        is_error: false,
        response_required: true,
    });
    assert!(pam.response_required.get());
    pam.respond(Secret::copy_from("right-made-up"));
    assert!(!pam.response_required.get());
    pam.abort();
    assert_eq!(
        pam.recorded(),
        ["start /etc/pam.d hyper-shell", "respond", "abort"]
    );
    assert_eq!(pam.take_responses().len(), 1);
}

/// The repository's target directory (where the fake libpam is built).
fn target_root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    option_env!("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), |dir| root.join(dir))
}

/// HyperTK's fake libpam source, next to this repository.
fn fake_source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../hypertk/crates/svc-pam/tests/fake_libpam/lib.rs")
}

/// The toolchain's `rustc`: the file next to `$CARGO`, else `rustc` on `PATH`.
fn rustc() -> PathBuf {
    std::env::var_os("CARGO")
        .map(PathBuf::from)
        .and_then(|cargo| cargo.parent().map(|dir| dir.join("rustc")))
        .filter(|rustc| rustc.is_file())
        .unwrap_or_else(|| PathBuf::from("rustc"))
}

/// The fake libpam (`$HYPERTK_FAKE_LIBPAM` when set, else built once per process under a lock file); `None` when its
/// source is not there.
fn fake_libpam() -> Option<PathBuf> {
    static BUILT: OnceLock<Option<PathBuf>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            if let Some(prebuilt) = std::env::var_os("HYPERTK_FAKE_LIBPAM") {
                return Some(PathBuf::from(prebuilt));
            }
            let source = fake_source();
            if !source.is_file() {
                return None;
            }
            let root = target_root().join("tmp/hyper-shell/fake-libpam");
            let dir = root.join("full");
            let scripts = root.join("default-scripts");
            fs::create_dir_all(&dir).expect("the fake's directory");
            fs::create_dir_all(&scripts).expect("the default scripts' directory");
            let lock = File::create(root.join("build.lock")).expect("the build lock");
            lock.lock().expect("lock the build");
            let output = dir.join("libpam.so.0");
            let fresh = match (
                fs::metadata(&output).and_then(|meta| meta.modified()),
                fs::metadata(&source).and_then(|meta| meta.modified()),
            ) {
                (Ok(output), Ok(source)) => output >= source,
                _ => false,
            };
            if !fresh {
                let partial = dir.join("libpam.so.0.partial");
                let mut command = Command::new(rustc());
                command.env_clear();
                for name in [
                    "PATH",
                    "RUSTUP_TOOLCHAIN",
                    "RUSTUP_HOME",
                    "CARGO_HOME",
                    "LIBRARY_PATH",
                ] {
                    if let Some(value) = std::env::var_os(name) {
                        command.env(name, value);
                    }
                }
                command
                    .env("HYPERTK_FAKE_PAM_DIR", &scripts)
                    .args(["--edition", "2024", "--crate-type", "cdylib"])
                    .args(["--crate-name", "pam_fake", "-C", "panic=abort"])
                    .args(["-C", "opt-level=1", "-C", "target-feature=-crt-static"])
                    .args([
                        "--check-cfg",
                        "cfg(fake_pam_no_confdir,fake_pam_no_setcred)",
                    ])
                    .arg("-o")
                    .arg(&partial)
                    .arg(&source);
                let result = command.output().expect("run rustc for the fake libpam");
                assert!(
                    result.status.success(),
                    "building the fake libpam failed:\n{}",
                    String::from_utf8_lossy(&result.stderr)
                );
                fs::rename(&partial, &output).expect("move the fake libpam into place");
            }
            lock.unlock().expect("unlock the build");
            Some(output)
        })
        .clone()
}

/// What the adapter emitted, in order.
#[derive(Clone, Debug, PartialEq)]
enum Seen {
    Message(PamMessage),
    Completed(PamOutcome),
}

fn watch(pam: &Pam) -> (Rc<RefCell<Vec<Seen>>>, [hypertk::Subscription; 2]) {
    let seen: Rc<RefCell<Vec<Seen>>> = Rc::default();
    let subscriptions = {
        let (a, b) = (seen.clone(), seen.clone());
        [
            pam.message
                .connect(move |message| a.borrow_mut().push(Seen::Message(message.clone()))),
            pam.completed
                .connect(move |outcome| b.borrow_mut().push(Seen::Completed(*outcome))),
        ]
    };
    (seen, subscriptions)
}

/// The fake's transcript lines of `script` so far.
fn transcript(dir: &Path, script: &str) -> Vec<String> {
    fs::read_to_string(dir.join(format!("{script}.log")))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn prompt() -> PamMessage {
    PamMessage {
        text: "Password: ".to_owned(),
        is_error: false,
        response_required: true,
    }
}

#[test]
fn a_wrong_and_a_right_password_through_the_fake_libpam() {
    let Some(libpam) = fake_libpam() else {
        println!("skipped: HyperTK's fake libpam source is not there");
        return;
    };
    let event_loop = event_loop();
    let dir = test_dir("pam-adapter");
    fs::write(
        dir.join("hyper-shell"),
        "auth\n  info \"Welcome\"\n  prompt-off \"Password: \" expect \"right-made-up\"\n",
    )
    .unwrap();
    let pam = Pam::connect(&DevHooks {
        libpam: Some(libpam),
        ..DevHooks::default()
    });
    let (seen, _subscriptions) = watch(&pam);
    let start = PamStart {
        config_directory: dir.clone(),
        service: "hyper-shell".to_owned(),
    };
    let limit = Duration::from_secs(10);

    assert!(pam.start(&start));
    assert!(pam.active.get());
    run_until(&event_loop, limit, "the prompt", || {
        pam.response_required.get()
    });
    pam.respond(Secret::copy_from("wrong-made-up"));
    run_until(&event_loop, limit, "the outcome", || !pam.active.get());
    assert_eq!(
        *seen.borrow(),
        [
            Seen::Message(PamMessage {
                text: "Welcome".to_owned(),
                is_error: false,
                response_required: false,
            }),
            Seen::Message(prompt()),
            Seen::Completed(PamOutcome::Failed),
        ]
    );
    let lines = transcript(&dir, "hyper-shell");
    assert!(
        lines.iter().any(|line| line == "answer 0 mismatch"),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("start service=hyper-shell "))
    );
    assert!(
        lines.iter().any(|line| line.ends_with("confdir=yes")),
        "{lines:?}"
    );
    assert!(!lines.iter().any(|line| line.contains("made-up")));

    seen.borrow_mut().clear();
    assert!(pam.start(&start));
    run_until(&event_loop, limit, "the prompt", || {
        pam.response_required.get()
    });
    pam.respond(Secret::copy_from("right-made-up"));
    run_until(&event_loop, limit, "the outcome", || !pam.active.get());
    assert_eq!(
        seen.borrow().last(),
        Some(&Seen::Completed(PamOutcome::Success))
    );
    assert!(
        transcript(&dir, "hyper-shell")
            .iter()
            .any(|line| line == "answer 0 match")
    );
}

#[test]
fn an_abort_ends_the_conversation_without_an_outcome() {
    let Some(libpam) = fake_libpam() else {
        println!("skipped: HyperTK's fake libpam source is not there");
        return;
    };
    let event_loop = event_loop();
    let dir = test_dir("pam-abort");
    fs::write(
        dir.join("hyper-shell"),
        "auth\n  prompt-off \"Password: \" expect \"right-made-up\"\n",
    )
    .unwrap();
    let pam = Pam::connect(&DevHooks {
        libpam: Some(libpam),
        ..DevHooks::default()
    });
    let (seen, _subscriptions) = watch(&pam);
    let start = PamStart {
        config_directory: dir.clone(),
        service: "hyper-shell".to_owned(),
    };
    assert!(pam.start(&start));
    run_until(&event_loop, Duration::from_secs(10), "the prompt", || {
        pam.response_required.get()
    });
    pam.abort();
    assert!(!pam.active.get() && !pam.response_required.get());
    // The worker answers the prompt with a conversation error and ends PAM; the adapter says nothing.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !transcript(&dir, "hyper-shell")
        .iter()
        .any(|line| line.starts_with("end "))
    {
        assert!(Instant::now() < deadline, "the conversation did not end");
        event_loop
            .dispatch(Some(Duration::from_millis(10)))
            .unwrap();
    }
    // Whatever the worker reports afterwards is dropped.
    run_for(&event_loop, Duration::from_millis(200));
    assert_eq!(*seen.borrow(), [Seen::Message(prompt())]);
    // A start after the abort runs a new conversation.
    assert!(pam.start(&start));
    pam.abort();
}

#[test]
fn a_libpam_that_does_not_open_makes_every_start_fail() {
    let dir = test_dir("pam-missing");
    let pam = Pam::connect(&DevHooks {
        libpam: Some(dir.join("libpam.so.0")),
        ..DevHooks::default()
    });
    let start = PamStart {
        config_directory: dir.clone(),
        service: "hyper-shell".to_owned(),
    };
    assert!(!pam.start(&start));
    assert!(!pam.start(&start));
    assert!(!pam.active.get());
}
