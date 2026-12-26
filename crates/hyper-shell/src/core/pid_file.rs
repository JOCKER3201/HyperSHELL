// Ported from hyper-shell (Apache-2.0):
//   Core/PidFile.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the reaper and the writer are `child_process::reap_command` and `write_command`, run through hypertk-svc-desktop's
// processes as the QML runs them; the runtime directory is `DevHooks::runtime_dir` (`XDG_RUNTIME_DIR`).
//
// Owner: p2-core.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::child_process;
use hypertk::{Prop, Signal, Subscription};

use crate::context::Shell;
use crate::core::nm_connections::commands::{self, Command};

/// The process id of a long-running program the shell starts, kept in `$XDG_RUNTIME_DIR/hyper-shell/<name>.pid` while it
/// runs, so that the next shell ends it when this one was stopped without ending it (Core/js/childProcess.js). Made
/// first, it ends what an earlier shell left (`signal_name`: TERM, or INT for a program that finishes its file on it) and
/// is `ready` after; the owner starts its program only then, and sets `pid` (and `extra`, given back by `ended`) while it
/// runs.
pub struct PidFile {
    /// `name`.
    pub name: String,
    /// `program`: the program's name, checked against the process's command line before it is ended.
    pub program: String,
    /// `signalName`.
    pub signal_name: String,
    /// `path`: `childProcess.pidFile(XDG_RUNTIME_DIR, name)`.
    pub path: String,
    /// `pid`: the running process's id, 0 for none.
    pub pid: Prop<u32>,
    /// `extra`: a line kept with it.
    pub extra: Prop<String>,
    /// `ready`: what an earlier shell left has been ended (or there was nothing).
    pub ready: Prop<bool>,
    /// `ended(extra)`: an earlier shell's process was ended; `extra` is what it kept.
    pub ended: Signal<String>,
    /// The writer runs.
    writing: Cell<bool>,
    /// `dirty`: write again after the write under way.
    dirty: Cell<bool>,
    subscriptions: RefCell<Vec<Subscription>>,
    this: Weak<PidFile>,
}

impl PidFile {
    /// Starts the reaper at once (`reaper.running: true`); `pid`, `extra` and `ready` changes write the file (`sync`).
    pub fn new(shell: &Shell, name: &str, program: &str, signal_name: &str) -> Rc<PidFile> {
        let runtime_dir = shell
            .hooks
            .runtime_dir
            .as_ref()
            .map(|dir| dir.to_string_lossy().into_owned());
        PidFile::at(
            &child_process::pid_file(runtime_dir.as_deref(), name),
            name,
            program,
            signal_name,
        )
    }

    /// A pid file at `path` (tests).
    pub(crate) fn at(path: &str, name: &str, program: &str, signal_name: &str) -> Rc<PidFile> {
        let this = Rc::new_cyclic(|this: &Weak<PidFile>| PidFile {
            name: name.to_owned(),
            program: program.to_owned(),
            signal_name: if signal_name.is_empty() {
                "TERM".to_owned()
            } else {
                signal_name.to_owned()
            },
            path: path.to_owned(),
            pid: Prop::new(0),
            extra: Prop::new(String::new()),
            ready: Prop::new(false),
            ended: Signal::new(),
            writing: Cell::new(false),
            dirty: Cell::new(false),
            subscriptions: RefCell::new(Vec::new()),
            this: this.clone(),
        });
        let mut subscriptions = Vec::new();
        {
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.pid.on_change(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.sync();
                }
            }));
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.extra.on_change(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.sync();
                }
            }));
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.ready.on_change(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.sync();
                }
            }));
        }
        *this.subscriptions.borrow_mut() = subscriptions;
        this.reap();
        this
    }

    /// The reaper: ends what an earlier shell left, then `ready`.
    fn reap(&self) {
        let weak = self.this.clone();
        let started = commands::run(
            Command::new(child_process::reap_command(
                &self.path,
                &self.program,
                Some(&self.signal_name),
            )),
            move |finished| {
                let Some(this) = weak.upgrade() else {
                    return;
                };
                let text = finished.stdout_text();
                let result = child_process::reap_result(Some(&text));
                if result.ended {
                    log::info!(
                        "{}: ended the {} an earlier shell left running",
                        this.name,
                        this.program
                    );
                    this.ended.emit(result.extra);
                }
                this.ready.set(true);
            },
        );
        if let Err(error) = started {
            // The QML's process that cannot start still exits: the owner goes on.
            log::warn!("{}: {error}", self.name);
            self.ready.set(true);
        }
    }

    /// `sync()`: writes the file once ready; a write asked while one runs is done after it (`dirty`).
    pub fn sync(&self) {
        if !self.ready.get_untracked() {
            return;
        }
        if self.writing.get() {
            self.dirty.set(true);
            return;
        }
        let extra = self.extra.get_untracked();
        let argv = child_process::write_command(
            &self.path,
            f64::from(self.pid.get_untracked()),
            Some(&extra),
        );
        self.writing.set(true);
        let weak = self.this.clone();
        let started = commands::run(Command::new(argv), move |_finished| {
            if let Some(this) = weak.upgrade() {
                this.writing.set(false);
                if this.dirty.replace(false) {
                    this.sync();
                }
            }
        });
        if let Err(error) = started {
            log::warn!("{}: {error}", self.name);
            self.writing.set(false);
        }
    }
}

#[cfg(test)]
mod tests;
