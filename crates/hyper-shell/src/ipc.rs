// hyper-shell, no QML counterpart: the shell's IPC server (HyperTK's IPC, the counterpart of Quickshell's IpcHandler
// and `qs ipc call`) and the JSON text of IPC answers as JavaScript's `JSON.stringify` writes it.
//
// Owner: p2-core (shell-core in P1). The targets are registered by their QML files' counterparts: `shell` in core/shell_state.rs,
// `frame` in core/keyboard_state.rs.

use std::io;

use hyper_shell_logic::js;
use hypertk::IpcServer;
use serde_json::Value;

/// The IPC name: the socket is `$XDG_RUNTIME_DIR/hypertk-ipc/hyper-shell.sock`; `hyper-shell ipc ...` calls it.
pub const IPC_NAME: &str = "hyper-shell";

/// Binds the server; `AddrInUse` when another hyper-shell answers on the socket.
pub fn bind() -> io::Result<IpcServer> {
    IpcServer::bind(IPC_NAME)
}

/// `JSON.stringify(value)`: compact, members in insertion order, numbers as JavaScript writes them (a whole number
/// without a fraction: `300`, not `300.0`; `js::number_to_string` otherwise).
pub fn js_json(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                out.push_str(&int.to_string());
            } else if let Some(int) = number.as_u64() {
                out.push_str(&int.to_string());
            } else {
                // JSON.stringify writes non-finite numbers as null; serde_json never holds one.
                let float = number.as_f64().unwrap_or(f64::NAN);
                if float.is_finite() {
                    out.push_str(&js::number_to_string(float));
                } else {
                    out.push_str("null");
                }
            }
        }
        // serde_json escapes exactly as JSON.stringify does: `"`, `\`, \b \f \n \r \t and the other control
        // characters as lower-case \u00xx.
        Value::String(text) => out.push_str(&Value::String(text.clone()).to_string()),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::Object(members) => {
            out.push('{');
            for (index, (name, member)) in members.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(name.clone()).to_string());
                out.push(':');
                write_value(member, out);
            }
            out.push('}');
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::js_json;

    #[test]
    fn numbers_are_written_as_javascript_writes_them() {
        // JSON.stringify({"DP-1": 300}) === '{"DP-1":300}'; JSON.stringify(300.5) === "300.5"; JSON.stringify(1e21)
        // === "1e+21"; JSON.stringify(0.1) === "0.1"; JSON.stringify(-0) === "0".
        assert_eq!(js_json(&json!({"DP-1": 300.0})), r#"{"DP-1":300}"#);
        assert_eq!(js_json(&json!(300.5)), "300.5");
        assert_eq!(js_json(&json!(1e21)), "1e+21");
        assert_eq!(js_json(&json!(0.1)), "0.1");
        assert_eq!(js_json(&json!(-0.0)), "0");
        assert_eq!(js_json(&json!(-7)), "-7");
    }

    #[test]
    fn members_keep_their_order_and_strings_their_escapes() {
        // JSON.stringify({b: 1, a: [true, null, "x\"\n\u0001"]}) === '{"b":1,"a":[true,null,"x\"\\n\\u0001"]}'
        let value = json!({"b": 1, "a": [true, null, "x\"\n\u{1}"]});
        assert_eq!(js_json(&value), r#"{"b":1,"a":[true,null,"x\"\n\u0001"]}"#);
        assert_eq!(js_json(&json!({})), "{}");
        assert_eq!(js_json(&json!([])), "[]");
    }
}

/// What the unit tests of the IPC targets share: a call through the client on another thread while this thread's loop
/// serves it.
#[cfg(test)]
pub(crate) mod testing {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use hypertk::IpcValue;
    use hypertk::core::EventLoop;

    /// `hypertk::ipc::call_at` on a thread of its own; the loop serves the server meanwhile (bounded by 10 s).
    pub(crate) fn call(
        event_loop: &EventLoop,
        path: &Path,
        target: &str,
        function: &str,
        args: &[&str],
    ) -> Result<IpcValue, String> {
        let (path, target, function) = (path.to_owned(), target.to_owned(), function.to_owned());
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let client =
            std::thread::spawn(move || hypertk::ipc::call_at(&path, &target, &function, &args));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !client.is_finished() {
            assert!(Instant::now() < deadline, "the IPC call did not end");
            event_loop
                .dispatch(Some(Duration::from_millis(10)))
                .expect("the loop dispatches");
        }
        client
            .join()
            .expect("the client thread")
            .expect("the IPC exchange")
    }
}
