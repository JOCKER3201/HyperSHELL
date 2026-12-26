// Ported from hyper-shell (Apache-2.0):
//   Modules/Home/Uninstaller.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: an AppImage is removed natively (std::fs, the effective user from rustix), with the checks and the messages of
// `uninstall::app_image_removal_script` (a regular file, never a symbolic link, owned by the effective user; the entry
// `DIR/ID.desktop`, else the first regular file named after the id's last `-` segment under DIR whose text names the
// AppImage; "removed: PATH" lines on success, "not owned: ..." or "missing: ..." on failure), instead of `sh -c` with
// the script; the Flatpak steps run the `flatpak` program as the QML runs it (hypertk-svc-desktop's processes, stdout,
// stderr and the exit code). `find`'s directory order is unspecified; the fallback entry is looked for in name order.
// A step that could not start reports exit code -1 with no output on the loop's next idle, as the QML's `Process`
// does through `Qt.callLater`. `Quickshell.env("HYPER_SHELL_FLATPAK")`, `XDG_DATA_HOME` and `HOME` are read in `new`.
//
// Owner: p3-home.

use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::uninstall::{self, Classified, FailureMessage, UninstallKind};
use hyper_shell_logic::home::home_desktop;
use hyper_shell_logic::js::{self, Env};
use hypertk::{Prop, Signal, Subscription};

use crate::context::Shell;
use crate::core::drag_controller::DragItem;

/// The step a job is at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UninstallStep {
    #[default]
    None,
    /// `flatpak list --app --columns=application,installation`.
    List,
    /// `flatpak uninstall ...`, or the AppImage's removal.
    Remove,
}

/// A job (`job`): `{ screen, app, name, kind, appId, path, entryId, installation, step }`.
#[derive(Clone, Debug, PartialEq)]
pub struct UninstallJob {
    pub screen: String,
    pub app: String,
    pub name: String,
    pub kind: UninstallKind,
    pub app_id: String,
    pub path: String,
    pub entry_id: String,
    pub installation: String,
    pub step: UninstallStep,
}

/// The last outcome (`lastOutcome`, for the dev hooks): `{ app, ok, key, output }` (`key` `None` on success, output
/// trimmed).
#[derive(Clone, Debug, PartialEq)]
pub struct UninstallOutcome {
    pub app: String,
    pub ok: bool,
    pub key: Option<FailureMessage>,
    pub output: String,
}

/// Removes an app the user confirmed in the uninstall dialog (`Uninstaller.qml`, on
/// `DragController::uninstall_confirmed`): a Flatpak app with `flatpak uninstall` for its own installation, an AppImage
/// by deleting its file and its entry in the user's applications directory. On success every item of the app leaves
/// the desktop, the dock and the folders (`HomeItems::remove_app`); on failure `failed` says why. One job at a time,
/// the others queued. The flatpak program is `HYPER_SHELL_FLATPAK`, else `flatpak`.
pub struct Uninstaller {
    /// `flatpak`.
    pub flatpak: String,
    /// `job`: the job under way.
    pub job: Prop<Option<UninstallJob>>,
    /// `lastOutcome`.
    pub last_outcome: Prop<Option<UninstallOutcome>>,
    /// `failed(screen, key, name)`.
    pub failed: Signal<(String, FailureMessage, String)>,
    /// `succeeded(screen, name)`.
    pub succeeded: Signal<(String, String)>,
    queue: RefCell<Vec<UninstallJob>>,
    shell: Shell,
    /// `{ XDG_DATA_HOME, HOME }` for `Uninstall.appImageDesktopDir`.
    env: Env,
    this: Weak<Uninstaller>,
    _confirmed: RefCell<Option<Subscription>>,
}

impl Uninstaller {
    /// Follows the drag controller's `uninstall_confirmed`.
    pub fn new(shell: &Shell) -> Rc<Uninstaller> {
        let var = |name: &str| std::env::var(name).unwrap_or_default();
        let flatpak = Some(var("HYPER_SHELL_FLATPAK"))
            .filter(|program| !program.is_empty())
            .unwrap_or_else(|| "flatpak".to_owned());
        let env = Env::new(&[
            ("XDG_DATA_HOME", &var("XDG_DATA_HOME")),
            ("HOME", &var("HOME")),
        ]);
        Uninstaller::with_environment(shell, flatpak, env)
    }

    /// An uninstaller with the flatpak program and the environment given (`new` reads them from the process).
    fn with_environment(shell: &Shell, flatpak: String, env: Env) -> Rc<Uninstaller> {
        let uninstaller = Rc::new_cyclic(|this| Uninstaller {
            flatpak,
            job: Prop::new(None),
            last_outcome: Prop::new(None),
            failed: Signal::new(),
            succeeded: Signal::new(),
            queue: RefCell::new(Vec::new()),
            shell: shell.clone(),
            env,
            this: this.clone(),
            _confirmed: RefCell::new(None),
        });
        let weak = Rc::downgrade(&uninstaller);
        let subscription =
            shell
                .drag_controller
                .uninstall_confirmed
                .connect(move |(screen, item, info)| {
                    if let Some(uninstaller) = weak.upgrade() {
                        uninstaller.start(screen, item, info);
                    }
                });
        *uninstaller._confirmed.borrow_mut() = Some(subscription);
        uninstaller
    }

    /// `start(screen, item, info)`: a job now, or queued behind the one under way.
    pub fn start(&self, screen: &str, item: &DragItem, info: &Classified) {
        let entry = hypertk::untracked(|| self.shell.home_items.entry_of(&item.app));
        let entry_name = entry
            .as_ref()
            .map(|entry| entry.name().to_owned())
            .unwrap_or_default();
        let (app_id, path) = match info {
            Classified::Flatpak { app_id } => (app_id.clone(), String::new()),
            Classified::AppImage { path } => (String::new(), path.clone()),
        };
        let next = UninstallJob {
            screen: screen.to_owned(),
            app: item.app.clone(),
            name: [entry_name, item.name.clone(), item.app.clone()]
                .into_iter()
                .find(|name| !name.is_empty())
                .unwrap_or_default(),
            kind: info.kind(),
            app_id,
            path,
            entry_id: entry
                .map(|entry| entry.id().to_owned())
                .unwrap_or_else(|| item.app.clone()),
            installation: String::new(),
            step: UninstallStep::None,
        };
        if self.job.get_untracked().is_some() {
            self.queue.borrow_mut().push(next);
            return;
        }
        self.run(next);
    }

    /// `run(next)`.
    fn run(&self, mut next: UninstallJob) {
        match next.kind {
            UninstallKind::Flatpak => {
                next.step = UninstallStep::List;
                self.job.set(Some(next));
                self.launch(uninstall::flatpak_list_command(&self.flatpak));
            }
            UninstallKind::AppImage => {
                next.step = UninstallStep::Remove;
                let dir = uninstall::app_image_desktop_dir(&self.env);
                let entry_id = home_desktop::entry_id(&next.entry_id);
                let path = next.path.clone();
                self.job.set(Some(next));
                let removal = remove_app_image(&path, Path::new(&dir), &entry_id);
                self.later(move |uninstaller| {
                    uninstaller.step_done(removal.code, &removal.out, &removal.err);
                });
            }
        }
    }

    /// Runs `f` on the loop's next idle (at once without a loop).
    fn later(&self, f: impl FnOnce(&Uninstaller) + 'static) {
        let weak = self.this.clone();
        let call = move || {
            if let Some(uninstaller) = weak.upgrade() {
                f(&uninstaller);
            }
        };
        match hypertk::core::EventLoop::current() {
            Some(event_loop) => event_loop.add_idle(call).detach(),
            None => call(),
        }
    }

    /// `runner.launch(command)`: a process with the shell's environment, stdout and stderr read; `step_done` once it has
    /// exited and both are read.
    fn launch(&self, command: Vec<String>) {
        let Some(event_loop) = hypertk::core::EventLoop::current() else {
            self.later(|uninstaller| uninstaller.step_done(-1, "", ""));
            return;
        };
        match hypertk_svc_desktop::process::run(
            &event_loop,
            hypertk_svc_desktop::ProcessBuilder::new(command),
        ) {
            Ok(output) => {
                let weak = self.this.clone();
                event_loop
                    .spawn_local(async move {
                        let output = output.await;
                        if let Some(uninstaller) = weak.upgrade() {
                            let out = String::from_utf8_lossy(&output.stdout).into_owned();
                            let err = String::from_utf8_lossy(&output.stderr).into_owned();
                            hypertk::batch(|| {
                                uninstaller.step_done(output.exit.code.unwrap_or(-1), &out, &err);
                            });
                        }
                    })
                    .detach();
            }
            // A program that could not be started never exits: the step fails.
            Err(_) => self.later(|uninstaller| uninstaller.step_done(-1, "", "")),
        }
    }

    /// `stepDone(code, out, err)`: a step's process has exited and its output is read.
    pub fn step_done(&self, code: i32, out: &str, err: &str) {
        let Some(mut current) = self.job.get_untracked() else {
            return;
        };
        if current.kind == UninstallKind::Flatpak && current.step == UninstallStep::List {
            current.installation = if code == 0 {
                uninstall::flatpak_installation(out, &current.app_id)
            } else {
                String::new()
            };
            if current.installation.is_empty() {
                self.job.set(Some(current));
                self.finish(
                    false,
                    Some(FailureMessage::Failed),
                    if err.is_empty() { out } else { err },
                );
                return;
            }
            current.step = UninstallStep::Remove;
            let command = uninstall::flatpak_uninstall_command(
                &self.flatpak,
                &current.installation,
                &current.app_id,
            );
            self.job.set(Some(current));
            self.later(move |uninstaller| uninstaller.launch(command));
            return;
        }
        if code == 0 {
            self.finish(true, None, out);
        } else {
            let key = uninstall::failure_message(current.kind, &current.installation, err);
            self.finish(false, Some(key), err);
        }
    }

    /// `finish(ok, key, output)`: logs a failure (`Uninstalling APP failed (KEY): OUTPUT`), then the next job.
    pub fn finish(&self, ok: bool, key: Option<FailureMessage>, output: &str) {
        let done = self.job.get_untracked();
        self.job.set(None);
        let output = js::trim(output).to_owned();
        self.last_outcome.set(Some(UninstallOutcome {
            app: done.as_ref().map(|job| job.app.clone()).unwrap_or_default(),
            ok,
            key,
            output: output.clone(),
        }));
        if let Some(done) = done {
            if ok {
                self.shell.home_items.remove_app(&done.app);
                self.succeeded.emit((done.screen, done.name));
            } else {
                let key = key.unwrap_or(FailureMessage::Failed);
                log::warn!(
                    "Uninstalling {} failed ({}): {output}",
                    done.app,
                    key.as_str()
                );
                self.failed.emit((done.screen, key, done.name));
            }
        }
        let next = {
            let mut queue = self.queue.borrow_mut();
            (!queue.is_empty()).then(|| queue.remove(0))
        };
        if let Some(next) = next {
            self.run(next);
        }
    }
}

/// What a removal step reported: its exit code and its stdout and stderr.
#[derive(Debug, Clone, PartialEq)]
struct StepOutput {
    code: i32,
    out: String,
    err: String,
}

impl StepOutput {
    fn failed(err: String) -> StepOutput {
        StepOutput {
            code: 1,
            out: String::new(),
            err: format!("{err}\n"),
        }
    }
}

/// The script's `check PATH`: a regular file, not a symbolic link, owned by the effective user.
fn check(path: &Path) -> Result<(), String> {
    let shown = path.display();
    let Ok(link) = fs::symlink_metadata(path) else {
        return Err(format!("missing: {shown}"));
    };
    if link.file_type().is_symlink() {
        return Err(format!("not owned: {shown} is a symbolic link"));
    }
    if !link.file_type().is_file() {
        return Err(format!("missing: {shown}"));
    }
    if link.uid() != rustix::process::geteuid().as_raw() {
        return Err(format!("not owned: {shown}"));
    }
    Ok(())
}

/// `find DIR -type f -name NAME -exec grep -l -F -- NEEDLE {} +`'s first file, in name order.
fn find_entry(dir: &Path, name: &str, needle: &str) -> Option<PathBuf> {
    let mut entries: Vec<_> = fs::read_dir(dir).ok()?.filter_map(Result::ok).collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            if let Some(found) = find_entry(&path, name, needle) {
                return Some(found);
            }
        } else if file_type.is_file()
            && entry.file_name().to_str() == Some(name)
            && fs::read(&path).is_ok_and(|bytes| {
                bytes
                    .windows(needle.len().max(1))
                    .any(|window| window == needle.as_bytes())
            })
        {
            return Some(path);
        }
    }
    None
}

/// `sh -c "$(Uninstall.appImageRemovalScript())" sh APPIMAGE DESKTOP_DIR ENTRY_ID`, natively.
fn remove_app_image(app_image: &str, dir: &Path, id: &str) -> StepOutput {
    if !app_image.starts_with('/') {
        return StepOutput::failed(format!("missing: {app_image} is not an absolute path"));
    }
    if id.is_empty() || id.contains('/') || id.starts_with('.') {
        return StepOutput::failed("missing: no desktop entry id".to_owned());
    }
    let app_image_path = Path::new(app_image);
    if let Err(error) = check(app_image_path) {
        return StepOutput::failed(error);
    }
    let mut entry = dir.join(format!("{id}.desktop"));
    if fs::symlink_metadata(&entry).is_err() {
        let last = id.rsplit('-').next().unwrap_or(id);
        match find_entry(dir, &format!("{last}.desktop"), app_image) {
            Some(found) => entry = found,
            None => {
                return StepOutput::failed(format!(
                    "missing: no entry for {id} in {}",
                    dir.display()
                ));
            }
        }
    }
    if let Err(error) = check(&entry) {
        return StepOutput::failed(error);
    }
    let mut out = String::new();
    if let Err(error) = fs::remove_file(app_image_path) {
        return StepOutput::failed(format!("rm: {app_image}: {error}"));
    }
    out.push_str(&format!("removed: {app_image}\n"));
    if let Err(error) = fs::remove_file(&entry) {
        return StepOutput {
            code: 1,
            out,
            err: format!("rm: {}: {error}\n", entry.display()),
        };
    }
    out.push_str(&format!("removed: {}\n", entry.display()));
    StepOutput {
        code: 0,
        out,
        err: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Duration;

    use super::*;
    use crate::core::drag_controller::testing::{SCREEN, event_loop, on_desktop, run_until, shell};

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    /// A fresh directory for a test's files, in the build's target directory (a binary's unit tests have no
    /// `CARGO_TARGET_TMPDIR`).
    fn test_dir(name: &str) -> PathBuf {
        let exe = std::env::current_exe().expect("the test binary");
        let dir = exe
            .parent()
            .expect("its directory")
            .join("p3-home-uninstaller")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("the test's directory");
        dir
    }

    fn item(app: &str) -> DragItem {
        DragItem {
            app: app.to_owned(),
            ..DragItem::default()
        }
    }

    fn uninstaller(shell: &Shell, flatpak: &str, data_home: &Path) -> Rc<Uninstaller> {
        Uninstaller::with_environment(
            shell,
            flatpak.to_owned(),
            Env::new(&[
                ("XDG_DATA_HOME", &data_home.display().to_string()),
                ("HOME", ""),
            ]),
        )
    }

    fn record(uninstaller: &Uninstaller) -> Rc<RefCell<Vec<(String, String, String)>>> {
        let log = Rc::new(RefCell::new(Vec::new()));
        {
            let log = log.clone();
            uninstaller
                .failed
                .connect(move |(screen, key, name)| {
                    log.borrow_mut()
                        .push((screen.clone(), key.as_str().to_owned(), name.clone()))
                })
                .detach();
        }
        {
            let log = log.clone();
            uninstaller
                .succeeded
                .connect(move |(screen, name)| {
                    log.borrow_mut()
                        .push((screen.clone(), "ok".to_owned(), name.clone()))
                })
                .detach();
        }
        log
    }

    #[test]
    fn the_flatpak_steps_list_then_uninstall_from_the_apps_installation() {
        let _loop = event_loop();
        let shell = shell();
        let dir = test_dir("flatpak");
        let uninstaller = uninstaller(&shell, "flatpak-fixture", &dir);
        assert_eq!(uninstaller.flatpak, "flatpak-fixture");
        let log = record(&uninstaller);
        uninstaller.job.set(Some(UninstallJob {
            screen: SCREEN.to_owned(),
            app: "org.example.Files".to_owned(),
            name: "Files".to_owned(),
            kind: UninstallKind::Flatpak,
            app_id: "org.example.Files".to_owned(),
            path: String::new(),
            entry_id: "org.example.Files".to_owned(),
            installation: String::new(),
            step: UninstallStep::List,
        }));
        // flatpak list --app --columns=application,installation, a system installation's app.
        uninstaller.step_done(
            0,
            "org.example.Other\tuser\norg.example.Files\tsystem\n",
            "",
        );
        let job = uninstaller.job.get().expect("still under way");
        assert_eq!(job.installation, "system");
        assert_eq!(job.step, UninstallStep::Remove);
        assert_eq!(
            uninstall::flatpak_uninstall_command("flatpak-fixture", "system", "org.example.Files"),
            [
                "flatpak-fixture",
                "uninstall",
                "-y",
                "--noninteractive",
                "--system",
                "org.example.Files"
            ]
        );
        // polkit refuses the system installation: needsAuthorization.
        uninstaller.step_done(1, "", "error: Not allowed: polkit authorization failed\n");
        assert!(uninstaller.job.get().is_none());
        assert_eq!(
            uninstaller.last_outcome.get(),
            Some(UninstallOutcome {
                app: "org.example.Files".to_owned(),
                ok: false,
                key: Some(FailureMessage::NeedsAuthorization),
                output: "error: Not allowed: polkit authorization failed".to_owned(),
            })
        );
        assert_eq!(
            *log.borrow(),
            [(
                SCREEN.to_owned(),
                "needsAuthorization".to_owned(),
                "Files".to_owned()
            )]
        );
    }

    #[test]
    fn an_app_flatpak_does_not_list_fails() {
        let _loop = event_loop();
        let shell = shell();
        let dir = test_dir("unlisted");
        let uninstaller = uninstaller(&shell, "flatpak-fixture", &dir);
        uninstaller.job.set(Some(UninstallJob {
            screen: SCREEN.to_owned(),
            app: "org.example.Files".to_owned(),
            name: "Files".to_owned(),
            kind: UninstallKind::Flatpak,
            app_id: "org.example.Files".to_owned(),
            path: String::new(),
            entry_id: "org.example.Files".to_owned(),
            installation: String::new(),
            step: UninstallStep::List,
        }));
        uninstaller.step_done(0, "org.example.Other\tuser\n", "");
        let outcome = uninstaller.last_outcome.get().expect("finished");
        assert_eq!(
            (outcome.ok, outcome.key),
            (false, Some(FailureMessage::Failed))
        );
        assert_eq!(
            outcome.output, "org.example.Other\tuser",
            "err || out, trimmed"
        );
    }

    #[test]
    fn a_real_process_reports_its_exit_and_a_missing_program_fails() {
        let shell = shell();
        let dir = test_dir("process");
        // `true` lists nothing and exits 0: the app is not listed.
        let uninstaller = uninstaller(&shell, "true", &dir);
        let id = shell
            .home_items
            .place_app("org.example.Files", &on_desktop(0, 0));
        uninstaller.start(
            SCREEN,
            &item("org.example.Files"),
            &Classified::Flatpak {
                app_id: "org.example.Files".into(),
            },
        );
        assert_eq!(
            uninstaller.job.get().map(|job| job.step),
            Some(UninstallStep::List)
        );
        assert!(run_until(ms(5000), || uninstaller.job.get().is_none()));
        let outcome = uninstaller.last_outcome.get().expect("finished");
        assert_eq!(
            (outcome.ok, outcome.key),
            (false, Some(FailureMessage::Failed))
        );
        assert!(shell.home_items.item(&id).is_some(), "nothing removed");
        // A program that cannot start never exits: the step fails.
        let missing = dir.join("no-such-flatpak");
        let uninstaller = super::Uninstaller::with_environment(
            &shell,
            missing.display().to_string(),
            Env::new(&[]),
        );
        uninstaller.start(
            SCREEN,
            &item("org.example.Files"),
            &Classified::Flatpak {
                app_id: "org.example.Files".into(),
            },
        );
        assert!(run_until(ms(5000), || uninstaller.job.get().is_none()));
        assert_eq!(
            uninstaller.last_outcome.get().unwrap().key,
            Some(FailureMessage::Failed)
        );
    }

    /// The AppImage `name` under `dir/apps` and its entry `id`.desktop under the data home's applications directory.
    fn app_image(dir: &Path, name: &str, id: &str) -> (PathBuf, PathBuf) {
        let apps = dir.join("apps");
        fs::create_dir_all(&apps).unwrap();
        let image = apps.join(name);
        fs::write(&image, b"\x7fELF fixture").unwrap();
        let entries = dir.join("applications");
        fs::create_dir_all(&entries).unwrap();
        let entry = entries.join(format!("{id}.desktop"));
        fs::write(
            &entry,
            format!("[Desktop Entry]\nExec={}\n", image.display()),
        )
        .unwrap();
        (image, entry)
    }

    #[test]
    fn an_owned_app_image_and_its_entry_are_removed_and_its_items_go() {
        let _loop = event_loop();
        let shell = shell();
        let dir = test_dir("appimage");
        let (image, entry) = app_image(&dir, "Notes.AppImage", "org.example.Notes");
        let id = shell
            .home_items
            .place_app("org.example.Notes", &on_desktop(0, 0));
        let uninstaller = uninstaller(&shell, "flatpak", &dir);
        let log = record(&uninstaller);
        uninstaller.start(
            SCREEN,
            &item("org.example.Notes"),
            &Classified::AppImage {
                path: image.display().to_string(),
            },
        );
        assert!(run_until(ms(2000), || uninstaller.job.get().is_none()));
        let outcome = uninstaller.last_outcome.get().expect("finished");
        assert!(outcome.ok, "{outcome:?}");
        assert_eq!(
            outcome.output,
            format!("removed: {}\nremoved: {}", image.display(), entry.display())
        );
        assert!(!image.exists() && !entry.exists());
        assert!(shell.home_items.item(&id).is_none(), "HomeItems.removeApp");
        assert_eq!(
            *log.borrow(),
            [(SCREEN.to_owned(), "ok".to_owned(), "Notes".to_owned())]
        );
    }

    #[test]
    fn a_symbolic_link_is_not_owned_and_a_missing_entry_fails() {
        let _loop = event_loop();
        let shell = shell();
        let dir = test_dir("refused");
        let (image, entry) = app_image(&dir, "Notes.AppImage", "org.example.Notes");
        let link = dir.join("apps").join("Link.AppImage");
        std::os::unix::fs::symlink(&image, &link).unwrap();
        let uninstaller = uninstaller(&shell, "flatpak", &dir);
        uninstaller.start(
            SCREEN,
            &item("org.example.Notes"),
            &Classified::AppImage {
                path: link.display().to_string(),
            },
        );
        assert!(run_until(ms(2000), || uninstaller.job.get().is_none()));
        let outcome = uninstaller.last_outcome.get().unwrap();
        assert_eq!(outcome.key, Some(FailureMessage::NotOwned));
        assert_eq!(
            outcome.output,
            format!("not owned: {} is a symbolic link", link.display())
        );
        assert!(image.exists() && entry.exists(), "nothing removed");
        // No entry for the id anywhere: missing, failed.
        fs::remove_file(&entry).unwrap();
        uninstaller.start(
            SCREEN,
            &item("org.example.Notes"),
            &Classified::AppImage {
                path: image.display().to_string(),
            },
        );
        assert!(run_until(ms(2000), || uninstaller.job.get().is_none()));
        let outcome = uninstaller.last_outcome.get().unwrap();
        assert_eq!(outcome.key, Some(FailureMessage::Failed));
        assert_eq!(
            outcome.output,
            format!(
                "missing: no entry for org.example.Notes in {}",
                dir.join("applications").display()
            )
        );
        assert!(image.exists());
    }

    #[test]
    fn the_fallback_entry_is_found_by_its_last_segment_and_its_text() {
        let _loop = event_loop();
        let shell = shell();
        let dir = test_dir("fallback");
        let apps = dir.join("apps");
        fs::create_dir_all(&apps).unwrap();
        let image = apps.join("Notes.AppImage");
        fs::write(&image, b"fixture").unwrap();
        // The id `vendor-tools-Notes` stands for applications/vendor/tools/Notes.desktop; another Notes.desktop does
        // not name the AppImage.
        let nested = dir.join("applications").join("vendor").join("tools");
        fs::create_dir_all(&nested).unwrap();
        let other = dir.join("applications").join("aaa");
        fs::create_dir_all(&other).unwrap();
        fs::write(
            other.join("Notes.desktop"),
            "[Desktop Entry]\nExec=/elsewhere/Notes\n",
        )
        .unwrap();
        let entry = nested.join("Notes.desktop");
        fs::write(
            &entry,
            format!("[Desktop Entry]\nExec=\"{}\" %U\n", image.display()),
        )
        .unwrap();
        let uninstaller = uninstaller(&shell, "flatpak", &dir);
        let job_item = item("vendor-tools-Notes");
        uninstaller.start(
            SCREEN,
            &job_item,
            &Classified::AppImage {
                path: image.display().to_string(),
            },
        );
        assert!(run_until(ms(2000), || uninstaller.job.get().is_none()));
        let outcome = uninstaller.last_outcome.get().unwrap();
        assert!(outcome.ok, "{outcome:?}");
        assert!(!entry.exists() && !image.exists());
        assert!(other.join("Notes.desktop").exists());
    }

    #[test]
    fn jobs_queue_one_at_a_time() {
        let _loop = event_loop();
        let shell = shell();
        let dir = test_dir("queue");
        let (first, _) = app_image(&dir, "Notes.AppImage", "org.example.Notes");
        let (second, _) = app_image(&dir, "Other.AppImage", "org.example.Other");
        let uninstaller = uninstaller(&shell, "flatpak", &dir);
        let log = record(&uninstaller);
        uninstaller.start(
            SCREEN,
            &item("org.example.Notes"),
            &Classified::AppImage {
                path: first.display().to_string(),
            },
        );
        uninstaller.start(
            "OTHER-1",
            &item("org.example.Other"),
            &Classified::AppImage {
                path: second.display().to_string(),
            },
        );
        assert_eq!(
            uninstaller.job.get().map(|job| job.app),
            Some("org.example.Notes".to_owned())
        );
        assert_eq!(uninstaller.queue.borrow().len(), 1);
        assert!(run_until(ms(2000), || log.borrow().len() == 2));
        assert_eq!(log.borrow()[0].2, "Notes");
        assert_eq!(
            log.borrow()[1],
            (
                "OTHER-1".to_owned(),
                "ok".to_owned(),
                "org.example.Other".to_owned()
            )
        );
        assert!(!first.exists() && !second.exists());
    }

    #[test]
    fn a_confirmed_uninstall_starts_a_job() {
        let _loop = event_loop();
        let shell = shell();
        let dir = test_dir("confirmed");
        let (image, _) = app_image(&dir, "Notes.AppImage", "org.example.Notes");
        let uninstaller = uninstaller(&shell, "flatpak", &dir);
        shell.drag_controller.uninstall_confirmed.emit((
            SCREEN.to_owned(),
            item("org.example.Notes"),
            Classified::AppImage {
                path: image.display().to_string(),
            },
        ));
        assert_eq!(
            uninstaller.job.get().map(|job| job.name),
            Some("Notes".to_owned())
        );
        assert!(run_until(ms(2000), || uninstaller.job.get().is_none()));
        assert!(uninstaller.last_outcome.get().unwrap().ok);
    }
}
