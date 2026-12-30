// hyper-shell, no QML counterpart: tests of the form dialog on a headless window with the real overlay: the fields it
// draws, the chips of a choice, the fields a choice hides, what Accept, Return, Cancel and a dismissal answer.
//
// Owner: settings-connectivity.

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::a11y::{Role, States};
use hypertk::input::Keysym;

use super::*;
use crate::frame::overlay::OverlayKind;
use std::time::Duration;

use crate::pages::connectivity::test_support::{Driver, event_loop, find, run_for};

type Answers = Rc<RefCell<Option<Option<Vec<String>>>>>;

/// An answer as text: `t:` a text, `s:` a secret, `c:` a choice.
fn show(value: &FormValue) -> String {
    match value {
        FormValue::Text(text) => format!("t:{text}"),
        FormValue::Secret(secret) => format!("s:{}", secret.expose()),
        FormValue::Choice(index) => format!("c:{index}"),
    }
}

fn spec() -> FormSpec {
    FormSpec {
        title: "Hidden".to_owned(),
        text: "Say how it is secured.".to_owned(),
        fields: vec![
            FormField::text("Network name", "", ""),
            FormField::choice("Security", &["None", "WPA2", "WPA3"], 1),
            FormField::secret("Password").shown_for(1, &[1, 2]),
        ],
        accept: "Connect".to_owned(),
    }
}

fn open(page: &Rc<PageContext>, spec: FormSpec) -> Answers {
    let answers: Answers = Rc::new(RefCell::new(None));
    let slot = answers.clone();
    show_form(
        page,
        &page.overlay,
        spec,
        Box::new(move |values| {
            *slot.borrow_mut() =
                Some(values.map(|values| values.iter().map(show).collect::<Vec<String>>()));
        }),
    );
    answers
}

fn window() -> (Driver, Rc<PageContext>) {
    let (window, page) = crate::testing::context(1000.0, 900.0);
    let driver = Driver::new(window);
    driver.frame();
    (driver, page)
}

#[test]
fn the_dialog_draws_a_field_per_entry_and_a_chip_per_option() {
    let (driver, page) = window();
    let _answers = open(&page, spec());
    driver.frame();
    assert_eq!(page.overlay.kind(), OverlayKind::Dialog);
    let root = page.overlay.item().clone();
    for name in ["Network name", "Password", "None", "WPA2", "WPA3"] {
        assert!(find(&root, name).is_some(), "no item named {name}");
    }
    let wpa2 = find(&root, "WPA2").unwrap();
    assert_eq!(wpa2.accessible().role.get_untracked(), Role::RadioButton);
    assert!(
        wpa2.accessible()
            .states
            .get_untracked()
            .contains(States::CHECKED),
        "the initial choice is selected"
    );
    assert!(
        !find(&root, "None")
            .unwrap()
            .accessible()
            .states
            .get_untracked()
            .contains(States::CHECKED)
    );
}

#[test]
fn a_field_shows_only_while_its_choice_is_one_of_the_given() {
    let (driver, page) = window();
    let _answers = open(&page, spec());
    driver.frame();
    let root = page.overlay.item().clone();
    let password = find(&root, "Password").unwrap();
    assert!(password.effective_visible());
    driver.click(&find(&root, "None").unwrap());
    assert!(
        !password.effective_visible(),
        "no password for an open network"
    );
    driver.click(&find(&root, "WPA3").unwrap());
    assert!(password.effective_visible());
}

#[test]
fn accept_answers_every_field_in_order() {
    let (driver, page) = window();
    let answers = open(&page, spec());
    driver.frame();
    let root = page.overlay.item().clone();
    driver.click(&find(&root, "Network name").unwrap());
    driver.type_text("Hidden Net");
    driver.click(&find(&root, "WPA3").unwrap());
    driver.click(&find(&root, "Password").unwrap());
    driver.type_text("hunter22hunter");
    assert!(page.overlay.activate("Connect"));
    assert_eq!(
        answers.borrow().clone(),
        Some(Some(vec![
            "t:Hidden Net".to_owned(),
            "c:2".to_owned(),
            "s:hunter22hunter".to_owned()
        ]))
    );
    assert_eq!(page.overlay.kind(), OverlayKind::None);
}

#[test]
fn a_hidden_field_answers_empty_even_when_something_was_typed_in_it() {
    let (driver, page) = window();
    let answers = open(&page, spec());
    driver.frame();
    let root = page.overlay.item().clone();
    driver.click(&find(&root, "Network name").unwrap());
    driver.type_text("Open Net");
    driver.click(&find(&root, "Password").unwrap());
    driver.type_text("leftover-secret");
    driver.click(&find(&root, "None").unwrap());
    assert!(page.overlay.activate("Connect"));
    assert_eq!(
        answers.borrow().clone(),
        Some(Some(vec![
            "t:Open Net".to_owned(),
            "c:0".to_owned(),
            "s:".to_owned()
        ]))
    );
}

#[test]
fn return_in_a_field_accepts_and_closes() {
    let (driver, page) = window();
    let answers = open(&page, spec());
    driver.frame();
    let root = page.overlay.item().clone();
    driver.click(&find(&root, "Network name").unwrap());
    driver.type_text("Quick");
    driver.key(Keysym::RETURN, 0);
    let got = answers.borrow().clone().expect("answered");
    assert_eq!(got.expect("not cancelled")[0], "t:Quick");
    assert_eq!(page.overlay.kind(), OverlayKind::None);
}

#[test]
fn cancel_answers_none() {
    let (driver, page) = window();
    let answers = open(&page, spec());
    driver.frame();
    let root = page.overlay.item().clone();
    driver.click(&find(&root, "Password").unwrap());
    driver.type_text("secret-text");
    assert!(page.overlay.activate("Cancel"));
    assert_eq!(answers.borrow().clone(), Some(None));
    assert_eq!(page.overlay.kind(), OverlayKind::None);
}

#[test]
fn closing_the_dialog_without_a_button_answers_none_on_the_next_turn() {
    // `form_async` waits for the answer: a dialog closed by Escape or a tap outside must end the wait.
    let event_loop = event_loop();
    let (driver, page) = window();
    let answers = open(&page, spec());
    driver.frame();
    let root = page.overlay.item().clone();
    driver.click(&find(&root, "Password").unwrap());
    driver.type_text("typed-and-abandoned");
    assert!(page.overlay.dismiss());
    assert_eq!(page.overlay.kind(), OverlayKind::None);
    assert_eq!(
        *answers.borrow(),
        None,
        "the answer is given on the next turn, after a button's own action would have come"
    );
    run_for(&event_loop, Duration::from_millis(50));
    assert_eq!(answers.borrow().clone(), Some(None));
}

#[test]
fn a_button_answers_once_not_twice() {
    let event_loop = event_loop();
    let (driver, page) = window();
    let count = Rc::new(std::cell::Cell::new(0));
    let seen = count.clone();
    show_form(
        &page,
        &page.overlay,
        spec(),
        Box::new(move |values| {
            assert!(values.is_some(), "Accept answers with the values");
            seen.set(seen.get() + 1);
        }),
    );
    driver.frame();
    assert!(page.overlay.activate("Connect"));
    run_for(&event_loop, Duration::from_millis(50));
    assert_eq!(count.get(), 1);
}

#[test]
fn a_choice_starts_on_its_initial_option_and_keeps_to_the_last_when_the_initial_is_too_big() {
    let (driver, page) = window();
    let answers = open(
        &page,
        FormSpec {
            title: "T".to_owned(),
            text: String::new(),
            fields: vec![FormField::choice("Pick", &["A", "B"], 9)],
            accept: "OK".to_owned(),
        },
    );
    driver.frame();
    assert!(page.overlay.activate("OK"));
    assert_eq!(answers.borrow().clone(), Some(Some(vec!["c:1".to_owned()])));
}
