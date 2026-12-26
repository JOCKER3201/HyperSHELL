// hyper-shell, no QML counterpart: a fake compositor for Night Light's tests, written from the Wayland wire format
// (wayland.xml of wayland 1.26.0: `wl_display`, `wl_registry`, `wl_callback`, `wl_output`) and the two protocols the
// native path speaks (wlr-gamma-control-unstable-v1, hyprland-ctm-control-v1).
//
// The tests of hypertk-svc-wayland run HyperWM's server core on a thread; this crate has no such dependency, so the
// fake here speaks the wire itself, on its own thread over one end of a socket pair (no WAYLAND_DISPLAY, no
// compositor): it announces the outputs and the managers it is told to, answers `get_gamma_control` with
// `gamma_size(n)` or `failed` per output, reads the ramp file `set_gamma` passes (SCM_RIGHTS) and records every
// request it gets. The client side is a `Connection` with its `GlobalList` and the outputs' proxies.
//
// Owner: p2-tiles-display.

use std::collections::HashMap;
use std::io::{IoSliceMut, Read, Write};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hypertk::core::{EventLoop, Interest};
use hypertk::protocols::GlobalList;
use hypertk::protocols::wayland::WL_OUTPUT_INTERFACE;
use hypertk::wayland_client::Connection;
use hypertk::{Memo, Prop, WaylandSource};
use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags};

use crate::core::night_light::OutputRef;

/// How the fake answers an output's `get_gamma_control`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GammaAnswer {
    /// `gamma_size(n)`.
    Size(u32),
    /// `failed`.
    Failed,
}

/// What the fake offers.
#[derive(Clone, Debug)]
pub(crate) struct FakeOptions {
    /// The outputs (their names are the test's: `wl_output` version 1 carries none) and their gamma answers.
    pub outputs: Vec<(&'static str, GammaAnswer)>,
    /// `zwlr_gamma_control_manager_v1` announced.
    pub gamma: bool,
    /// `hyprland_ctm_control_manager_v1` announced.
    pub ctm: bool,
}

/// A request the fake received, as the tests read them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Request {
    GetGammaControl {
        output: String,
    },
    /// `set_gamma` with the bytes of the file it passed.
    SetGamma {
        output: String,
        ramp: Vec<u8>,
    },
    DestroyGammaControl {
        output: String,
    },
    SetCtm {
        output: String,
        matrix: [f64; 9],
    },
    CommitCtm,
    BindCtm,
}

#[derive(Default)]
struct Log {
    requests: Mutex<Vec<Request>>,
    changed: Condvar,
}

/// The fake's thread and the client side of the connection.
pub(crate) struct FakeCompositor {
    pub conn: Connection,
    pub globals: Rc<GlobalList>,
    /// The outputs as the client sees them, in the order of `FakeOptions::outputs`.
    pub outputs: Vec<OutputRef>,
    log: Arc<Log>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FakeCompositor {
    pub(crate) fn start(options: FakeOptions) -> FakeCompositor {
        let (client, server) = UnixStream::pair().expect("a socket pair");
        let log = Arc::new(Log::default());
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (log, stop, options) = (log.clone(), stop.clone(), options.clone());
            std::thread::spawn(move || Server::new(server, options, log).run(&stop))
        };
        let conn = Connection::connect_to_fd(OwnedFd::from(client)).expect("the client connection");
        let globals = Rc::new(GlobalList::new(&conn).expect("the registry"));
        let outputs = globals
            .find_all(WL_OUTPUT_INTERFACE.name)
            .iter()
            .zip(&options.outputs)
            .map(|(info, (name, _))| OutputRef {
                name: (*name).to_owned(),
                proxy: globals
                    .bind_global(info, &WL_OUTPUT_INTERFACE, 1..=4)
                    .expect("an output bound"),
            })
            .collect();
        conn.roundtrip().expect("a round trip");
        FakeCompositor {
            conn,
            globals,
            outputs,
            log,
            stop,
            thread: Some(thread),
        }
    }

    /// The outputs as a memo (what the shell's screens give the native path).
    pub(crate) fn outputs_memo(&self) -> (Prop<Vec<OutputRef>>, Memo<Vec<OutputRef>>) {
        let prop = Prop::new(self.outputs.clone());
        let memo = prop.read_only();
        (prop, memo)
    }

    /// The connection plugged into `event_loop` (the services' events arrive as the loop runs).
    pub(crate) fn attach(&self, event_loop: &EventLoop) {
        event_loop
            .add_source(
                self.conn.get_fd(),
                Interest::READABLE,
                WaylandSource::new(self.conn.clone()),
            )
            .expect("the Wayland source")
            .detach();
    }

    /// Every request so far.
    pub(crate) fn requests(&self) -> Vec<Request> {
        self.log.requests.lock().expect("the log").clone()
    }

    /// Forgets the requests so far.
    pub(crate) fn clear(&self) {
        self.log.requests.lock().expect("the log").clear();
    }

    /// Runs `event_loop` until `predicate` holds for the requests (the client's requests flushed first); false after
    /// `timeout`.
    pub(crate) fn wait_for(
        &self,
        event_loop: &EventLoop,
        timeout: Duration,
        predicate: impl Fn(&[Request]) -> bool,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            let _ = self.conn.flush();
            {
                let requests = self.log.requests.lock().expect("the log");
                if predicate(&requests) {
                    return true;
                }
                let (_requests, _) = self
                    .log
                    .changed
                    .wait_timeout(requests, Duration::from_millis(5))
                    .expect("the log");
            }
            if Instant::now() >= deadline {
                return false;
            }
            event_loop
                .dispatch(Some(Duration::from_millis(5)))
                .expect("the loop dispatches");
        }
    }
}

impl Drop for FakeCompositor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What an object id of the client is.
#[derive(Clone, Copy, Debug)]
enum Object {
    Display,
    Registry,
    Output(usize),
    GammaManager,
    GammaControl(usize),
    CtmManager,
}

/// A global the fake announces.
#[derive(Clone, Copy)]
enum Global {
    Output(usize),
    GammaManager,
    CtmManager,
}

struct Server {
    socket: UnixStream,
    options: FakeOptions,
    log: Arc<Log>,
    objects: HashMap<u32, Object>,
    globals: Vec<Global>,
    input: Vec<u8>,
    fds: Vec<OwnedFd>,
}

/// One message's arguments, read in order.
struct Args<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Args<'_> {
    fn uint(&mut self) -> u32 {
        let value = u32::from_ne_bytes(
            self.bytes[self.at..self.at + 4]
                .try_into()
                .expect("4 bytes"),
        );
        self.at += 4;
        value
    }

    fn int(&mut self) -> i32 {
        self.uint() as i32
    }

    fn string(&mut self) -> String {
        let length = self.uint() as usize;
        let text = &self.bytes[self.at..self.at + length.saturating_sub(1)];
        self.at += length.div_ceil(4) * 4;
        String::from_utf8_lossy(text).into_owned()
    }
}

impl Server {
    fn new(socket: UnixStream, options: FakeOptions, log: Arc<Log>) -> Server {
        socket
            .set_read_timeout(Some(Duration::from_millis(10)))
            .expect("a read timeout");
        let mut globals: Vec<Global> = (0..options.outputs.len()).map(Global::Output).collect();
        if options.gamma {
            globals.push(Global::GammaManager);
        }
        if options.ctm {
            globals.push(Global::CtmManager);
        }
        Server {
            socket,
            options,
            log,
            objects: HashMap::from([(1, Object::Display)]),
            globals,
            input: Vec::new(),
            fds: Vec::new(),
        }
    }

    fn run(mut self, stop: &AtomicBool) {
        let mut buffer = vec![0_u8; 4096];
        while !stop.load(Ordering::SeqCst) {
            let mut space = [MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(28))];
            let mut control = RecvAncillaryBuffer::new(&mut space);
            let received = rustix::net::recvmsg(
                &self.socket,
                &mut [IoSliceMut::new(&mut buffer)],
                &mut control,
                RecvFlags::CMSG_CLOEXEC,
            );
            match received {
                Ok(message) if message.bytes == 0 => return,
                Ok(message) => {
                    for cmsg in control.drain() {
                        if let RecvAncillaryMessage::ScmRights(received) = cmsg {
                            self.fds.extend(received);
                        }
                    }
                    self.input.extend_from_slice(&buffer[..message.bytes]);
                    self.handle_input();
                }
                Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) => {}
                Err(_) => return,
            }
        }
    }

    fn handle_input(&mut self) {
        while self.input.len() >= 8 {
            let object = u32::from_ne_bytes(self.input[0..4].try_into().expect("4 bytes"));
            let word = u32::from_ne_bytes(self.input[4..8].try_into().expect("4 bytes"));
            let (size, opcode) = ((word >> 16) as usize, (word & 0xffff) as u16);
            if self.input.len() < size {
                return;
            }
            let message: Vec<u8> = self.input.drain(..size).collect();
            self.handle(object, opcode, &message[8..]);
        }
    }

    fn record(&self, request: Request) {
        self.log.requests.lock().expect("the log").push(request);
        self.log.changed.notify_all();
    }

    fn output_name(&self, index: usize) -> String {
        self.options.outputs[index].0.to_owned()
    }

    fn send(&mut self, object: u32, opcode: u16, args: &[u8]) {
        let size = 8 + args.len();
        let mut message = Vec::with_capacity(size);
        message.extend_from_slice(&object.to_ne_bytes());
        message.extend_from_slice(&(((size as u32) << 16) | u32::from(opcode)).to_ne_bytes());
        message.extend_from_slice(args);
        let _ = self.socket.write_all(&message);
    }

    fn handle(&mut self, object: u32, opcode: u16, bytes: &[u8]) {
        let mut args = Args { bytes, at: 0 };
        let Some(kind) = self.objects.get(&object).copied() else {
            return;
        };
        match (kind, opcode) {
            // wl_display.sync(callback): done, then delete_id.
            (Object::Display, 0) => {
                let callback = args.uint();
                self.send(callback, 0, &0_u32.to_ne_bytes());
                self.send(1, 1, &callback.to_ne_bytes());
            }
            // wl_display.get_registry(registry): every global.
            (Object::Display, 1) => {
                let registry = args.uint();
                self.objects.insert(registry, Object::Registry);
                for (index, global) in self.globals.clone().into_iter().enumerate() {
                    let (interface, version) = match global {
                        Global::Output(_) => ("wl_output", 1_u32),
                        Global::GammaManager => ("zwlr_gamma_control_manager_v1", 1),
                        Global::CtmManager => ("hyprland_ctm_control_manager_v1", 1),
                    };
                    let mut event = Vec::new();
                    event.extend_from_slice(&(index as u32 + 1).to_ne_bytes());
                    event.extend_from_slice(&wire_string(interface));
                    event.extend_from_slice(&version.to_ne_bytes());
                    self.send(registry, 0, &event);
                }
            }
            // wl_registry.bind(name, interface, version, id).
            (Object::Registry, 0) => {
                let name = args.uint();
                let _interface = args.string();
                let _version = args.uint();
                let id = args.uint();
                match self.globals.get(name as usize - 1) {
                    Some(Global::Output(index)) => {
                        self.objects.insert(id, Object::Output(*index));
                    }
                    Some(Global::GammaManager) => {
                        self.objects.insert(id, Object::GammaManager);
                    }
                    Some(Global::CtmManager) => {
                        self.objects.insert(id, Object::CtmManager);
                        self.record(Request::BindCtm);
                    }
                    None => {}
                }
            }
            // zwlr_gamma_control_manager_v1.get_gamma_control(id, output).
            (Object::GammaManager, 0) => {
                let id = args.uint();
                let output = args.uint();
                let Some(Object::Output(index)) = self.objects.get(&output).copied() else {
                    return;
                };
                self.objects.insert(id, Object::GammaControl(index));
                self.record(Request::GetGammaControl {
                    output: self.output_name(index),
                });
                match self.options.outputs[index].1 {
                    GammaAnswer::Size(size) => self.send(id, 0, &size.to_ne_bytes()),
                    GammaAnswer::Failed => self.send(id, 1, &[]),
                }
            }
            // zwlr_gamma_control_v1.set_gamma(fd).
            (Object::GammaControl(index), 0) => {
                let ramp = if self.fds.is_empty() {
                    Vec::new()
                } else {
                    let mut file = std::fs::File::from(self.fds.remove(0));
                    let mut ramp = Vec::new();
                    let _ = file.read_to_end(&mut ramp);
                    ramp
                };
                self.record(Request::SetGamma {
                    output: self.output_name(index),
                    ramp,
                });
            }
            // zwlr_gamma_control_v1.destroy.
            (Object::GammaControl(index), 1) => {
                self.objects.remove(&object);
                self.send(1, 1, &object.to_ne_bytes());
                self.record(Request::DestroyGammaControl {
                    output: self.output_name(index),
                });
            }
            // hyprland_ctm_control_manager_v1.set_ctm_for_output(output, 9 × fixed).
            (Object::CtmManager, 0) => {
                let output = args.uint();
                let matrix: [f64; 9] = std::array::from_fn(|_| f64::from(args.int()) / 256.0);
                let Some(Object::Output(index)) = self.objects.get(&output).copied() else {
                    return;
                };
                self.record(Request::SetCtm {
                    output: self.output_name(index),
                    matrix,
                });
            }
            (Object::CtmManager, 1) => self.record(Request::CommitCtm),
            _ => {}
        }
    }
}

/// A wire string: length with the NUL, the bytes, the NUL, padded to 4.
fn wire_string(text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(text.len() as u32 + 1).to_ne_bytes());
    bytes.extend_from_slice(text.as_bytes());
    bytes.push(0);
    while bytes.len() % 4 != 0 {
        bytes.push(0);
    }
    bytes
}
