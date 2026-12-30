//! hyper-shell, no QML counterpart: HyperTK's event loop inside the compositor's (docs/SHELL-P7.md section 4.2;
//! HyperTK's docs/EMBEDDED.md section 5.3), on the compositor's event loop manager. HyperTK uses this driver only
//! while the compositor answers the contract's own event-loop calls (`Host::watch_fd`, `Host::add_timer`) with
//! `NotSupported`.
//!
//! The trait's rules, as this driver keeps them:
//!
//! - every wake runs as `hyperwm_compositor::embed::isolation::call_shell(|_| wake())`: an isolated shell call (the
//!   in-call flag set, events queued until it returns, a restart on a panic, the crash reporter quiet);
//! - a wake is never dropped: one that would run while a shell call runs (`isolation::in_shell_call()`: a descriptor
//!   already readable or a deadline already past when HyperTK arms it from inside a shell call) is deferred until
//!   after the compositor's next `epoll_wait`, where no shell call runs;
//! - the descriptor stays HyperTK's: it is duplicated (`rustix::io::dup`) before `do_on_readable`, which owns and
//!   closes what it gets;
//! - dropping the returned guard cancels the wait (`remove_readable_waiter` for the watch and for the deferral).
//!
//! The waits are written against a small [`Reactor`] (the manager's readable waiters and the shell-call isolation):
//! the binary's is [`Compositor`], and the unit tests drive the same waits with a reactor of their own, on real
//! descriptors and timerfds.
//!
//! Deadlines are waited for on a timerfd of their own, read through `do_on_readable` like any descriptor. The
//! deferral is a timer source too, never an idle one: the manager's `do_later` is a Wayland idle source, and
//! `dispatch_idle` runs idle sources added from inside one in the same pass, so a wake that defers again from its
//! own deferred run would keep the compositor from ever reaching `epoll_wait` again. A deferral is a timerfd that
//! is still disarmed when `do_on_readable` sees it (which calls back at once only for a readable descriptor) and is
//! armed for one nanosecond right after: the compositor's loop sees it on its next `epoll_wait`, after the clients'
//! requests of that iteration. The contract's zero `EventLoopTimer` would need
//! `hyperwm_utils::memory::make_shared`, and hyperwm-utils is no dependency of this package (a deviation reported to
//! the integrator: it needs a manifest change).

use std::cell::{Cell, RefCell};
use std::os::fd::{BorrowedFd, OwnedFd};
use std::rc::Rc;
use std::time::{Duration, Instant};

use hypertk::embedded::{LoopDriver, LoopGuard};
use hyperwm_compositor::embed::isolation;
use hyperwm_compositor::helpers::memory::memory::Wp;
use hyperwm_compositor::managers::event_loop::event_loop_manager::{
    G_EVENT_LOOP_MANAGER, ReadableWaiter,
};
use rustix::time::{
    Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, timerfd_create,
    timerfd_settime,
};

/// The loop driver over the compositor's event loop (the binary hands it to the shell factory).
pub fn compositor_loop() -> Option<Rc<dyn LoopDriver>> {
    Some(Rc::new(Driver(Rc::new(Compositor))))
}

/// What the driver needs from the compositor: its event loop manager's readable waiters and its shell-call
/// isolation.
trait Reactor: 'static {
    /// One watched descriptor, for [`Reactor::unwatch`].
    type Watch: 'static;

    /// `do_on_readable`: owns `fd` and calls `ready` once when it is readable, at once when it already is. `None`
    /// when it is not watched (called back already, or the descriptor could not be added, which is logged).
    fn watch(&self, fd: OwnedFd, ready: Box<dyn FnOnce()>) -> Option<Self::Watch>;

    /// `remove_readable_waiter`: the watch ends without calling back and its descriptor is closed.
    fn unwatch(&self, watch: &Self::Watch);

    /// `isolation::in_shell_call`.
    fn in_shell_call(&self) -> bool;

    /// `isolation::call_shell(|_| wake())`.
    fn call_shell(&self, wake: Box<dyn FnOnce()>);
}

/// HyperWM's event loop manager and shell-call isolation.
struct Compositor;

impl Reactor for Compositor {
    type Watch = Wp<ReadableWaiter>;

    fn watch(&self, fd: OwnedFd, ready: Box<dyn FnOnce()>) -> Option<Wp<ReadableWaiter>> {
        let Some(manager) = G_EVENT_LOOP_MANAGER.try_pin() else {
            log::warn!("the compositor's event loop is gone: a wake of the shell is lost");
            return None;
        };
        let waiter = manager.do_on_readable(fd.into(), ready);
        drop(manager);
        waiter.valid().then_some(waiter)
    }

    fn unwatch(&self, watch: &Wp<ReadableWaiter>) {
        if let Some(manager) = G_EVENT_LOOP_MANAGER.try_pin() {
            manager.remove_readable_waiter(watch);
        }
    }

    fn in_shell_call(&self) -> bool {
        isolation::in_shell_call()
    }

    fn call_shell(&self, wake: Box<dyn FnOnce()>) {
        // `None` when no shell is registered or the wake panicked (the compositor then restarted the shell).
        let _ = isolation::call_shell(|_| wake());
    }
}

/// The driver over a reactor.
struct Driver<R: Reactor>(Rc<R>);

/// One wait: cancelled when its guard drops.
struct Wait<R: Reactor> {
    reactor: Rc<R>,
    /// Cleared when the guard drops: a deferred wake that comes later does nothing.
    live: Cell<bool>,
    /// The watch of the descriptor (or of the deadline's timerfd) while it is watched.
    watch: RefCell<Option<R::Watch>>,
    /// The deferral while one is pending: its watch, and its timerfd.
    deferred: RefCell<Option<(R::Watch, OwnedFd)>>,
    /// The wake, until it ran.
    wake: RefCell<Option<Box<dyn FnOnce()>>>,
    /// A deadline's timerfd, kept open while it is waited for.
    timer: RefCell<Option<OwnedFd>>,
}

/// The guard: the wait is cancelled when it drops.
struct Guard<R: Reactor>(Rc<Wait<R>>);

impl<R: Reactor> Drop for Guard<R> {
    fn drop(&mut self) {
        let wait = &self.0;
        wait.live.set(false);
        wait.wake.borrow_mut().take();
        let watch = wait.watch.borrow_mut().take();
        let deferred = wait.deferred.borrow_mut().take();
        if let Some(watch) = &watch {
            wait.reactor.unwatch(watch);
        }
        if let Some((watch, _timer)) = &deferred {
            wait.reactor.unwatch(watch);
        }
        drop(deferred);
        wait.timer.borrow_mut().take();
    }
}

impl<R: Reactor> Wait<R> {
    fn new(reactor: &Rc<R>, wake: Box<dyn FnOnce()>) -> Rc<Wait<R>> {
        Rc::new(Wait {
            reactor: reactor.clone(),
            live: Cell::new(true),
            watch: RefCell::new(None),
            deferred: RefCell::new(None),
            wake: RefCell::new(Some(wake)),
            timer: RefCell::new(None),
        })
    }

    /// The descriptor is ready (or the deadline passed): wakes HyperTK in a shell call, or defers.
    fn fire(self: &Rc<Self>) {
        if !self.live.get() {
            return;
        }
        if self.reactor.in_shell_call() {
            self.defer();
            return;
        }
        let Some(wake) = self.wake.borrow_mut().take() else {
            return;
        };
        self.watch.borrow_mut().take();
        self.timer.borrow_mut().take();
        self.reactor.call_shell(wake);
    }

    /// Runs `fire` after the compositor's next `epoll_wait` (see the module docs: never an idle source).
    fn defer(self: &Rc<Self>) {
        if self.deferred.borrow().is_some() {
            return;
        }
        let fds = disarmed_timer().and_then(|timer| {
            let duplicate = rustix::io::dup(&timer)?;
            Ok((timer, duplicate))
        });
        let (timer, duplicate) = match fds {
            Ok(fds) => fds,
            Err(error) => {
                log::warn!("no timer to defer a wake of the shell ({error}): the wake is lost");
                return;
            }
        };
        let weak = Rc::downgrade(self);
        // Disarmed, the timerfd is not readable: the reactor watches it instead of calling back at once.
        let ready = Box::new(move || {
            if let Some(wait) = weak.upgrade() {
                wait.deferred.borrow_mut().take();
                wait.fire();
            }
        });
        let Some(watch) = self.reactor.watch(duplicate, ready) else {
            log::warn!("a wake of the shell cannot be deferred: the wake is lost");
            return;
        };
        if let Err(error) = arm(&timer, Duration::ZERO) {
            log::warn!("a deferred wake of the shell cannot be armed ({error}): the wake is lost");
            self.reactor.unwatch(&watch);
            return;
        }
        *self.deferred.borrow_mut() = Some((watch, timer));
    }

    /// Watches `fd` (a duplicate the reactor owns).
    fn watch(self: &Rc<Self>, fd: OwnedFd) {
        let weak = Rc::downgrade(self);
        // The reactor calls back at once when the descriptor already is readable.
        let ready = Box::new(move || {
            if let Some(wait) = weak.upgrade() {
                wait.watch.borrow_mut().take();
                wait.fire();
            }
        });
        if let Some(watch) = self.reactor.watch(fd, ready) {
            *self.watch.borrow_mut() = Some(watch);
        }
    }
}

/// A disarmed monotonic timerfd.
fn disarmed_timer() -> rustix::io::Result<OwnedFd> {
    timerfd_create(
        TimerfdClockId::Monotonic,
        TimerfdFlags::CLOEXEC | TimerfdFlags::NONBLOCK,
    )
}

/// Arms `timer` to become readable after `delay` (a zero delay waits one nanosecond: a zero `it_value` disarms).
fn arm(timer: &OwnedFd, delay: Duration) -> rustix::io::Result<()> {
    let nanos = delay.subsec_nanos().max(u32::from(delay.as_secs() == 0));
    let spec = Itimerspec {
        it_interval: Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        },
        it_value: Timespec {
            tv_sec: i64::try_from(delay.as_secs()).unwrap_or(i64::MAX),
            tv_nsec: i64::from(nanos),
        },
    };
    timerfd_settime(timer, TimerfdTimerFlags::empty(), &spec)?;
    Ok(())
}

/// A timerfd that becomes readable at `deadline` (monotonic clock; a deadline that passed fires at once).
fn timer_at(deadline: Instant) -> rustix::io::Result<OwnedFd> {
    let fd = disarmed_timer()?;
    arm(&fd, deadline.saturating_duration_since(Instant::now()))?;
    Ok(fd)
}

impl<R: Reactor> LoopDriver for Driver<R> {
    fn when_readable(&self, fd: BorrowedFd<'_>, wake: Box<dyn FnOnce()>) -> LoopGuard {
        let wait = Wait::new(&self.0, wake);
        match rustix::io::dup(fd) {
            Ok(duplicate) => wait.watch(duplicate),
            Err(error) => {
                log::warn!(
                    "the shell's descriptor cannot be watched ({error}): waking after the next poll"
                );
                wait.defer();
            }
        }
        Box::new(Guard(wait))
    }

    fn at(&self, deadline: Instant, wake: Box<dyn FnOnce()>) -> LoopGuard {
        let wait = Wait::new(&self.0, wake);
        match timer_at(deadline).and_then(|timer| {
            let duplicate = rustix::io::dup(&timer)?;
            Ok((timer, duplicate))
        }) {
            Ok((timer, duplicate)) => {
                *wait.timer.borrow_mut() = Some(timer);
                wait.watch(duplicate);
            }
            Err(error) => {
                log::warn!("no timer for the shell ({error}): waking after the next poll");
                wait.defer();
            }
        }
        Box::new(Guard(wait))
    }
}

#[cfg(test)]
mod tests {
    //! The driver's waits on a reactor that keeps its watches in a list and calls back the readable ones on each
    //! `poll` (one `epoll_wait` of the compositor), on real descriptors and timerfds; its shell call sets the in-call
    //! flag like HyperWM's isolation.

    use super::*;
    use std::io::Write;
    use std::os::fd::{AsFd, AsRawFd, RawFd};
    use std::os::unix::net::UnixStream;

    /// A watch: its id, the descriptor the reactor owns, and the callback.
    type Entry = (u64, OwnedFd, Box<dyn FnOnce()>);

    #[derive(Default)]
    struct TestReactor {
        watches: RefCell<Vec<Entry>>,
        next: Cell<u64>,
        in_call: Cell<bool>,
        /// The descriptors handed to `watch`, in order.
        handed: RefCell<Vec<RawFd>>,
        /// Whether each wake ran inside a shell call.
        wakes_in_call: RefCell<Vec<bool>>,
    }

    impl Reactor for TestReactor {
        type Watch = u64;

        fn watch(&self, fd: OwnedFd, ready: Box<dyn FnOnce()>) -> Option<u64> {
            self.handed.borrow_mut().push(fd.as_raw_fd());
            if readable(&fd) {
                drop(fd);
                ready();
                return None;
            }
            let id = self.next.get() + 1;
            self.next.set(id);
            self.watches.borrow_mut().push((id, fd, ready));
            Some(id)
        }

        fn unwatch(&self, watch: &u64) {
            let removed = self.take(*watch);
            drop(removed);
        }

        fn in_shell_call(&self) -> bool {
            self.in_call.get()
        }

        fn call_shell(&self, wake: Box<dyn FnOnce()>) {
            assert!(!self.in_call.get(), "a shell call inside a shell call");
            self.in_call.set(true);
            wake();
            self.in_call.set(false);
        }
    }

    impl TestReactor {
        fn take(&self, id: u64) -> Option<Entry> {
            let mut watches = self.watches.borrow_mut();
            let index = watches.iter().position(|(watch, _, _)| *watch == id)?;
            Some(watches.remove(index))
        }

        /// One `epoll_wait`: every watch readable now is called back once (the readable ones are collected first).
        fn poll(&self) {
            let ready: Vec<u64> = self
                .watches
                .borrow()
                .iter()
                .filter(|(_, fd, _)| readable(fd))
                .map(|(id, _, _)| *id)
                .collect();
            for id in ready {
                if let Some((_, fd, ready)) = self.take(id) {
                    drop(fd);
                    ready();
                }
            }
        }

        /// Polls until `done` holds or two seconds passed; returns `done()`.
        fn pump_until(&self, done: impl Fn() -> bool) -> bool {
            let start = Instant::now();
            while !done() && start.elapsed() < Duration::from_secs(2) {
                self.poll();
                std::thread::sleep(Duration::from_millis(1));
            }
            done()
        }

        fn watching(&self) -> usize {
            self.watches.borrow().len()
        }
    }

    fn readable(fd: impl AsFd) -> bool {
        let mut fds = [rustix::event::PollFd::new(
            &fd,
            rustix::event::PollFlags::IN,
        )];
        let now = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        rustix::event::poll(&mut fds, Some(&now)).expect("poll") > 0
    }

    fn is_open(fd: RawFd) -> bool {
        // SAFETY: the number is only queried; a closed one answers EBADF.
        let fd = unsafe { BorrowedFd::borrow_raw(fd) };
        rustix::io::fcntl_getfd(fd).is_ok()
    }

    /// A driver over a fresh reactor, and a counter of wakes.
    fn setup() -> (Rc<TestReactor>, Driver<TestReactor>, Rc<Cell<u32>>) {
        let reactor = Rc::new(TestReactor::default());
        (reactor.clone(), Driver(reactor), Rc::new(Cell::new(0)))
    }

    /// A wake that counts its runs and records whether it ran inside a shell call.
    fn wake(reactor: &Rc<TestReactor>, runs: &Rc<Cell<u32>>) -> Box<dyn FnOnce()> {
        let (reactor, runs) = (Rc::downgrade(reactor), runs.clone());
        Box::new(move || {
            runs.set(runs.get() + 1);
            if let Some(reactor) = reactor.upgrade() {
                let in_call = reactor.in_call.get();
                reactor.wakes_in_call.borrow_mut().push(in_call);
            }
        })
    }

    #[test]
    fn a_readable_descriptor_wakes_the_shell_once_inside_a_shell_call() {
        let (reactor, driver, runs) = setup();
        let (mut writer, reader) = UnixStream::pair().expect("a socket pair");
        let _guard = driver.when_readable(reader.as_fd(), wake(&reactor, &runs));
        assert_eq!(reactor.watching(), 1, "the descriptor is watched");
        reactor.poll();
        assert_eq!(runs.get(), 0, "nothing to read yet");

        writer.write_all(b"x").expect("write");
        reactor.poll();
        assert_eq!(runs.get(), 1);
        assert_eq!(*reactor.wakes_in_call.borrow(), [true]);
        assert_eq!(reactor.watching(), 0);
        reactor.poll();
        assert_eq!(runs.get(), 1, "a wake runs once");
    }

    #[test]
    fn the_reactor_gets_a_duplicate_and_the_shells_descriptor_stays_open() {
        let (reactor, driver, runs) = setup();
        let (_writer, reader) = UnixStream::pair().expect("a socket pair");
        let guard = driver.when_readable(reader.as_fd(), wake(&reactor, &runs));
        let handed = reactor.handed.borrow()[0];
        assert_ne!(handed, reader.as_raw_fd(), "the reactor owns a duplicate");
        assert!(is_open(handed));

        drop(guard);
        assert_eq!(reactor.watching(), 0, "the guard removed the watch");
        assert!(!is_open(handed), "the duplicate is closed with the watch");
        assert!(
            is_open(reader.as_raw_fd()),
            "the shell's descriptor stays open"
        );
    }

    #[test]
    fn dropping_the_guard_cancels_the_wait() {
        let (reactor, driver, runs) = setup();
        let (mut writer, reader) = UnixStream::pair().expect("a socket pair");
        let guard = driver.when_readable(reader.as_fd(), wake(&reactor, &runs));
        drop(guard);
        writer.write_all(b"x").expect("write");
        reactor.poll();
        assert_eq!(runs.get(), 0);

        let guard = driver.at(
            Instant::now() + Duration::from_millis(5),
            wake(&reactor, &runs),
        );
        drop(guard);
        std::thread::sleep(Duration::from_millis(10));
        reactor.poll();
        assert_eq!(runs.get(), 0, "a dropped deadline does not fire");
        assert_eq!(reactor.watching(), 0);
    }

    #[test]
    fn a_deadline_wakes_the_shell_when_it_passes() {
        let (reactor, driver, runs) = setup();
        let deadline = Instant::now() + Duration::from_millis(30);
        let _guard = driver.at(deadline, wake(&reactor, &runs));
        reactor.poll();
        assert_eq!(runs.get(), 0, "not before the deadline");
        assert!(reactor.pump_until(|| runs.get() == 1), "the deadline fired");
        assert!(Instant::now() >= deadline);
        assert_eq!(*reactor.wakes_in_call.borrow(), [true]);
        assert_eq!(reactor.watching(), 0, "the timerfd's watch ended");
    }

    #[test]
    fn a_wake_due_during_a_shell_call_is_deferred_to_the_next_poll_and_still_delivered() {
        let (reactor, driver, runs) = setup();
        let (mut writer, reader) = UnixStream::pair().expect("a socket pair");
        writer.write_all(b"x").expect("write");

        // Armed from inside a shell call: the descriptor is already readable, so the reactor calls back at once,
        // inside the call, and the driver defers. The deadline that already passed fires inside the call too, or at
        // the first poll below, still inside a shell call.
        reactor.in_call.set(true);
        let _guard = driver.when_readable(reader.as_fd(), wake(&reactor, &runs));
        let _late = driver.at(Instant::now(), wake(&reactor, &runs));
        assert_eq!(runs.get(), 0, "no wake inside the shell call");
        assert_eq!(reactor.watching(), 2);

        // A poll during another shell call defers again instead of dropping.
        std::thread::sleep(Duration::from_millis(2));
        reactor.poll();
        assert_eq!(runs.get(), 0);
        assert_eq!(reactor.watching(), 2, "deferred again");

        reactor.in_call.set(false);
        assert!(
            reactor.pump_until(|| runs.get() == 2),
            "both wakes delivered"
        );
        assert_eq!(*reactor.wakes_in_call.borrow(), [true, true]);
        assert_eq!(reactor.watching(), 0);
    }

    #[test]
    fn dropping_the_guard_cancels_a_pending_deferral() {
        let (reactor, driver, runs) = setup();
        let (mut writer, reader) = UnixStream::pair().expect("a socket pair");
        writer.write_all(b"x").expect("write");
        reactor.in_call.set(true);
        let guard = driver.when_readable(reader.as_fd(), wake(&reactor, &runs));
        reactor.in_call.set(false);
        assert_eq!(reactor.watching(), 1, "the deferral waits");
        drop(guard);
        assert_eq!(reactor.watching(), 0, "the guard removed the deferral");
        std::thread::sleep(Duration::from_millis(2));
        reactor.poll();
        assert_eq!(runs.get(), 0);
    }
}
