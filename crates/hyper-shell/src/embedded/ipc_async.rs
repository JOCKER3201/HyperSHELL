//! hyper-shell, no QML counterpart: a non-blocking client of HyperTK's IPC for the shell inside HyperWM.
//!
//! The shell runs on the compositor's thread and must never wait for another process (or for its own IPC server,
//! which runs on the same thread): [`send`] connects, writes the request at once (one short line fits the socket's
//! buffer) and reads the answer when the event loop serves the socket, then hands it to the caller's callback. The
//! wire format is HyperTK's (`hypertk::ipc`, version 1): one request line, one answer line, `{"ok":R}` or
//! `{"error":"..."}`.

use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::rc::Rc;

use hypertk::core::{EventLoop, Interest, Registration};

/// What the server answered: `ok`'s value, or the server's error message (also an I/O error or an answer that does
/// not parse, as text).
pub(crate) type Answer = Result<serde_json::Value, String>;

/// The callback that gets the answer.
pub(crate) type OnAnswer = Box<dyn FnOnce(Answer)>;

/// The request line HyperTK's IPC reads (`hypertk::ipc::call_at`'s).
pub(crate) fn request_line(target: &str, function: &str, args: &[String]) -> String {
    let request = serde_json::json!({
        "call": { "target": target, "function": function, "args": args }
    });
    format!("{request}\n")
}

/// A call in flight: the stream, what came back so far, the loop registration and the callback.
struct Pending {
    stream: UnixStream,
    answer: Vec<u8>,
    registration: Option<Registration>,
    on_answer: Option<OnAnswer>,
}

thread_local! {
    /// The calls whose answers are not read yet.
    static PENDING: RefCell<Vec<Rc<RefCell<Pending>>>> = const { RefCell::new(Vec::new()) };
}

/// Calls `target function args` on the IPC server at `socket` without blocking. The request is written before this
/// returns; `on_answer` runs later on this thread with the answer, when the current event loop serves the socket.
/// Without an event loop on this thread nobody reads the answer: the server still runs the call and `on_answer` is
/// dropped unrun. `Err` when the socket does not take the request (no server, a full buffer).
pub(crate) fn send(
    socket: &Path,
    target: &str,
    function: &str,
    args: &[String],
    on_answer: impl FnOnce(Answer) + 'static,
) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_nonblocking(true)?;
    stream.write_all(request_line(target, function, args).as_bytes())?;
    let Some(event_loop) = EventLoop::current() else {
        return Ok(());
    };
    let pending = Rc::new(RefCell::new(Pending {
        stream,
        answer: Vec::new(),
        registration: None,
        on_answer: Some(Box::new(on_answer)),
    }));
    let weak = Rc::downgrade(&pending);
    let fd = pending.borrow().stream.as_fd().try_clone_to_owned()?;
    let registration = event_loop.add_fd(fd.as_fd(), Interest::READABLE, move |_| {
        if let Some(pending) = weak.upgrade() {
            read_answer(&pending);
        }
    })?;
    pending.borrow_mut().registration = Some(registration);
    // The registration's callback holds a weak handle; the pending call keeps itself until its answer is read.
    PENDING.with(|calls| calls.borrow_mut().push(pending));
    Ok(())
}

/// Whether calls are still waiting for their answers on this thread (tests).
#[cfg(test)]
pub(crate) fn pending() -> bool {
    PENDING.with(|calls| !calls.borrow().is_empty())
}

/// Reads what the server wrote; at the end of the answer forgets the call and runs its callback.
fn read_answer(pending: &Rc<RefCell<Pending>>) {
    let failure = {
        let mut call = pending.borrow_mut();
        let mut buffer = [0u8; 1024];
        loop {
            match call.stream.read(&mut buffer) {
                Ok(0) => break Some(None),
                Ok(n) => call.answer.extend_from_slice(&buffer[..n]),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break None,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => break Some(Some(error.to_string())),
            }
        }
    };
    let ended = failure.is_some();
    if !ended && !pending.borrow().answer.contains(&b'\n') {
        return;
    }
    let (answer, on_answer) = {
        let mut call = pending.borrow_mut();
        call.registration = None;
        (std::mem::take(&mut call.answer), call.on_answer.take())
    };
    PENDING.with(|calls| {
        calls
            .borrow_mut()
            .retain(|other| !Rc::ptr_eq(other, pending))
    });
    let result = match failure.flatten() {
        Some(error) => Err(error),
        None => parse_answer(&answer),
    };
    if let Some(on_answer) = on_answer {
        on_answer(result);
    }
}

/// The server's answer line: `ok`'s value or `error`'s message.
pub(crate) fn parse_answer(answer: &[u8]) -> Answer {
    let end = answer
        .iter()
        .position(|b| *b == b'\n')
        .unwrap_or(answer.len());
    let line = answer[..end].trim_ascii();
    if line.is_empty() {
        return Err("the server closed without an answer".to_owned());
    }
    let value: serde_json::Value =
        serde_json::from_slice(line).map_err(|error| format!("an invalid answer: {error}"))?;
    if let Some(ok) = value.get("ok") {
        return Ok(ok.clone());
    }
    match value.get("error") {
        Some(error) => Err(error
            .as_str()
            .map_or_else(|| error.to_string(), str::to_owned)),
        None => Err("an answer without ok or error".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hypertk::{IpcHandler, IpcServer, IpcType, IpcValue};

    #[test]
    fn answers_are_ok_values_or_error_messages() {
        assert_eq!(
            parse_answer(b"{\"ok\":null}\n"),
            Ok(serde_json::Value::Null)
        );
        assert_eq!(
            parse_answer(b"{\"ok\":\"text\"}\n"),
            Ok(serde_json::Value::String("text".into()))
        );
        assert_eq!(
            parse_answer(b"{\"error\":\"no function\"}\n"),
            Err("no function".into())
        );
        assert!(parse_answer(b"").is_err());
        assert!(parse_answer(b"{}\n").is_err());
        assert!(parse_answer(b"nonsense\n").is_err());
    }

    #[test]
    fn the_request_line_is_hypertks() {
        let line = request_line("settings", "open", &["display".into()]);
        assert!(line.ends_with('\n') && !line.trim_end().contains('\n'));
        let value: serde_json::Value = serde_json::from_str(&line).expect("JSON");
        assert_eq!(
            value,
            serde_json::json!({
                "call": { "target": "settings", "function": "open", "args": ["display"] }
            })
        );
    }

    #[test]
    fn the_answer_comes_back_through_the_loop() {
        let event_loop = EventLoop::new().expect("an event loop");
        let dir = hypertk::core::testing::ShortTempDir::new("hsias").expect("a short directory");
        let server = IpcServer::bind_at(&dir.path().join("ipc.sock")).expect("a private server");
        let handler = IpcHandler::new(&server, "echo");
        handler.function(
            "say",
            &[("text", IpcType::String)],
            IpcType::String,
            |args| match args.first() {
                Some(IpcValue::String(text)) => IpcValue::String(text.clone()),
                _ => IpcValue::Void,
            },
        );
        let answers = Rc::new(RefCell::new(Vec::new()));
        for (function, args) in [("say", vec!["hello".to_owned()]), ("nothing", Vec::new())] {
            let answers = answers.clone();
            send(&server.path(), "echo", function, &args, move |answer| {
                answers.borrow_mut().push(answer)
            })
            .expect("sent");
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while pending() {
            assert!(
                std::time::Instant::now() < deadline,
                "the answers did not come"
            );
            event_loop
                .dispatch(Some(std::time::Duration::from_millis(10)))
                .expect("the loop dispatches");
        }
        let answers = answers.borrow();
        assert_eq!(answers.len(), 2);
        assert!(answers.contains(&Ok(serde_json::Value::String("hello".into()))));
        assert!(answers.iter().any(Result::is_err));
    }

    #[test]
    fn a_missing_server_is_an_error_at_once() {
        let dir = hypertk::core::testing::ShortTempDir::new("hsiam").expect("a short directory");
        assert!(send(&dir.path().join("none.sock"), "a", "b", &[], |_| {}).is_err());
    }
}
