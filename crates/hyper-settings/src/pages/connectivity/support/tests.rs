// hyper-shell, no QML counterpart: tests of what the connectivity pages share: the one-shot future, program runs
// waited for, the bound values of service properties, and the sentence helpers. Expected values come from the types'
// documentation (docs/SETTINGS.md section 6.4 for the values, `KeyInfo::validate` for the ranges).
//
// Owner: settings-connectivity.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk_dbus::Secret;

use futures_lite::future::block_on;

use super::*;
use crate::data::store::StoreError;
use crate::pages::connectivity::test_support::{DirectRunner, write_script};

#[test]
fn a_oneshot_delivers_its_value_once() {
    let (sender, receiver) = oneshot();
    sender.send(7u8);
    assert_eq!(block_on(receiver), Some(7));
}

#[test]
fn a_dropped_sender_ends_the_wait_with_none() {
    let (sender, receiver) = oneshot::<u8>();
    drop(sender);
    assert_eq!(block_on(receiver), None);
}

#[test]
fn a_value_sent_while_waiting_wakes_the_future() {
    let (sender, receiver) = oneshot();
    let mut future = Box::pin(receiver);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(std::future::Future::poll(future.as_mut(), &mut cx).is_pending());
    sender.send("ready");
    assert_eq!(
        std::future::Future::poll(future.as_mut(), &mut cx),
        std::task::Poll::Ready(Some("ready"))
    );
}

#[test]
fn a_program_run_is_waited_for_with_its_output_and_environment() {
    let dir = crate::testing::tmp_dir("support-run");
    let script = write_script(&dir, "echo-args", "echo \"$1 $2 $MARK\"");
    let runner = DirectRunner::new();
    let output = block_on(run_async(
        &*runner,
        script.to_str().unwrap(),
        &["a", "b"],
        &[("MARK", "m")],
    ))
    .expect("the program ran");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a b m\n");
    assert!(runner.log.borrow()[0].ends_with("echo-args a b"));
}

#[test]
fn a_missing_program_is_an_error_not_a_hang() {
    let runner = DirectRunner::new();
    let result = block_on(run_async(&*runner, "/nonexistent/program", &[], &[]));
    assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn a_bool_source_follows_its_value_and_writes_while_writable() {
    let on = Prop::new(false);
    let writable = Prop::new(true);
    let written = Rc::new(Cell::new(None));
    let source = bool_source(
        "test/flag",
        {
            let on = on.clone();
            move || on.get()
        },
        {
            let writable = writable.clone();
            move || writable.get()
        },
        {
            let written = written.clone();
            move |value| {
                written.set(Some(value));
                Ok(())
            }
        },
    );
    assert_eq!(source.get(), Variant::Boolean(false));
    on.set(true);
    assert_eq!(source.get(), Variant::Boolean(true));
    assert!(source.writable().get());
    source.set(Variant::Boolean(false)).expect("writable");
    assert_eq!(written.get(), Some(false));
    writable.set(false);
    assert!(!source.writable().get());
    assert!(matches!(
        source.set(Variant::Boolean(true)),
        Err(StoreError::NotWritable(_))
    ));
    assert_eq!(
        written.get(),
        Some(false),
        "a refused write does not reach the service"
    );
    // A value of another type never reaches the closure.
    writable.set(true);
    assert!(matches!(
        source.set(Variant::String("x".into())),
        Err(StoreError::Invalid(_))
    ));
}

#[test]
fn a_double_source_validates_its_range() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let source = double_source("test/level", (-1.0, 1.0), || 0.25, || true, {
        let seen = seen.clone();
        move |value| {
            seen.borrow_mut().push(value);
            Ok(())
        }
    });
    assert_eq!(source.get(), Variant::Double(0.25));
    source.set(Variant::Double(0.5)).expect("inside the range");
    assert!(matches!(
        source.set(Variant::Double(1.5)),
        Err(StoreError::Invalid(_))
    ));
    assert_eq!(*seen.borrow(), [0.5]);
}

#[test]
fn a_secret_string_source_is_marked_secret() {
    let plain = string_source("test/a", false, String::new, || true, |_| Ok(()));
    let secret = string_source("test/b", true, String::new, || true, |_| Ok(()));
    assert!(!plain.secret());
    assert!(secret.secret());
}

#[test]
fn synthetic_keys_name_themselves_by_their_last_segment() {
    let info = synthetic_key(
        "network/hotspot/band",
        "s",
        Variant::String(String::new()),
        KeyKind::String,
    );
    assert_eq!(info.name, "band");
    assert_eq!(info.key.path(), "network/hotspot/band");
    assert_eq!(info.value_type.as_str(), "s");
}

#[test]
fn sentences_start_with_a_capital() {
    assert_eq!(describe(&"connection refused"), "Connection refused");
    assert_eq!(describe(&""), "");
}

#[test]
fn a_secret_source_hands_the_write_a_secret_and_never_shows_the_value() {
    let received: Rc<RefCell<Option<Secret>>> = Rc::default();
    let value = secret_source("x/password", || true, {
        let received = received.clone();
        move |secret| {
            *received.borrow_mut() = Some(secret);
            Ok(())
        }
    });
    assert!(value.secret(), "the layout report prints bullets");
    value
        .set(Variant::String("correct horse".to_owned()))
        .expect("writable");
    let secret = received.borrow_mut().take().expect("the write ran");
    assert_eq!(secret.expose(), "correct horse");
    // Nothing of it is read back.
    assert_eq!(value.get(), Variant::String(String::new()));
    assert!(!format!("{secret:?}").contains("correct horse"));
}
