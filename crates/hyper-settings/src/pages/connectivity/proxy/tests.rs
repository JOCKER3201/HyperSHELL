// hyper-shell, no QML counterpart: tests of the Proxy page (docs/SETTINGS.md section 5.9): its rows are GNOME's proxy
// keys, checked against GNOME's schema sources as the core reads them (`testing::model_with_gnome`, skipped while
// that has not landed), and its conditions are the contract's.
//
// Owner: settings-connectivity.

use super::*;
use crate::data::KeyKind;
use crate::page::ControlSpec;
use crate::pages::connectivity::tests::gnome_model;

#[test]
fn the_page_places_every_proxy_key_of_the_contract_once() {
    let page = page();
    let mut keys: Vec<String> = page
        .placed_keys()
        .iter()
        .map(|key| key.path().to_owned())
        .collect();
    keys.sort();
    let mut expected: Vec<String> = [
        "/system/proxy/mode",
        "/system/proxy/autoconfig-url",
        "/system/proxy/use-same-proxy",
        "/system/proxy/ignore-hosts",
        "/system/proxy/http/host",
        "/system/proxy/http/port",
        "/system/proxy/http/use-authentication",
        "/system/proxy/http/authentication-user",
        "/system/proxy/http/authentication-password",
        "/system/proxy/https/host",
        "/system/proxy/https/port",
        "/system/proxy/ftp/host",
        "/system/proxy/ftp/port",
        "/system/proxy/socks/host",
        "/system/proxy/socks/port",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    expected.sort();
    assert_eq!(keys, expected);
}

#[test]
fn the_keys_exist_with_the_types_the_controls_need() {
    let Some(model) = gnome_model() else { return };
    let page = page();
    for key in page.placed_keys() {
        assert!(
            model.key(&key).is_some(),
            "{} is not in GNOME's schemas",
            key.path()
        );
    }
    let mode = model.key(&KeyRef::new(MODE)).unwrap();
    let KeyKind::Enum { nicks } = &mode.kind else {
        panic!("the mode is an enumeration: {:?}", mode.kind);
    };
    // The button group's values are exactly the enumeration's nicks.
    let ControlSpec::Kind(ControlKind::ButtonGroup { options }) = &page.row(MODE).unwrap().control
    else {
        panic!("the mode is a button group");
    };
    let mut offered: Vec<_> = options
        .iter()
        .map(|option| option.value.as_str().unwrap().to_owned())
        .collect();
    let mut nicks = nicks.clone();
    offered.sort();
    nicks.sort();
    assert_eq!(offered, nicks);
    for port in ["http", "https", "ftp", "socks"] {
        let info = model
            .key(&KeyRef::owned(format!("/system/proxy/{port}/port")))
            .unwrap();
        assert_eq!(info.value_type.as_str(), "i", "{port}");
    }
    assert_eq!(
        model.key(&KeyRef::new(IGNORE)).unwrap().value_type.as_str(),
        "as"
    );
    assert_eq!(
        model
            .key(&KeyRef::new("/system/proxy/http/authentication-password"))
            .unwrap()
            .value_type
            .as_str(),
        "s"
    );
}

#[test]
fn the_password_row_is_secret_and_the_conditions_follow_the_mode() {
    let page = page();
    let password = page
        .row("/system/proxy/http/authentication-password")
        .unwrap();
    assert!(password.secret);
    assert!(matches!(
        password.control,
        ControlSpec::Kind(ControlKind::Password { .. })
    ));
    let url = page.row(URL).unwrap();
    assert_eq!(
        url.visible_when,
        Some(Condition::Equals(KeyRef::new(MODE), "auto"))
    );
    let servers = page
        .sections
        .iter()
        .find(|section| section.title == Some("Servers"))
        .unwrap();
    assert_eq!(servers.visible_when, Some(manual()));
    // The other protocols hide while the HTTP proxy serves them all.
    for row in servers.rows.iter().filter(|row| {
        ["/https/", "/ftp/", "/socks/"]
            .iter()
            .any(|part| row.id.contains(part))
    }) {
        assert_eq!(row.visible_when, Some(manual_separate()), "{}", row.id);
    }
    let user = page.row("/system/proxy/http/authentication-user").unwrap();
    assert_eq!(
        user.visible_when,
        Some(Condition::True(KeyRef::new(HTTP_AUTH)))
    );
}

#[test]
fn ports_are_steppers_over_the_port_range() {
    let page = page();
    let ControlSpec::Kind(ControlKind::Stepper(params)) =
        &page.row("/system/proxy/http/port").unwrap().control
    else {
        panic!("a port is a stepper");
    };
    assert_eq!(
        (params.min, params.max, params.step, params.integer),
        (0.0, 65535.0, 1.0, true)
    );
}

// ---- every row, operated through its control ---------------------------------------------------------------------

use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk::input::Keysym;

use crate::data::KeyRef;
use crate::frame::page_view::PageView;
use crate::page::PageContext;
use crate::pages::connectivity::test_support::Driver;

/// The xkb Control bit.
const CONTROL: u32 = 1 << 2;

/// The Proxy page in a window tall enough to show every row.
struct Fx {
    driver: Driver,
    page: Rc<PageContext>,
    view: Rc<PageView>,
}

impl Fx {
    fn start() -> Fx {
        let (window, page) = crate::testing::context(1000.0, 3000.0);
        let view = PageView::new(&page, &super::page());
        window.content_item().add_child(view.item());
        view.item().width.set(1000.0);
        view.item().height.set(3000.0);
        let driver = Driver::new(window);
        driver.frame();
        Fx { driver, page, view }
    }

    fn value(&self, path: &str) -> Variant {
        self.page
            .store
            .value(&KeyRef::owned(path.to_owned()))
            .unwrap_or_else(|| panic!("{path} is in the model"))
            .get()
    }

    fn part(&self, row: &str, part: &str) -> hypertk::Item {
        self.view
            .row(row)
            .unwrap_or_else(|| panic!("no row {row}"))
            .control()
            .cloned()
            .unwrap_or_else(|| panic!("row {row} has no control"))
            .parts()
            .into_iter()
            .find(|(name, _)| *name == part)
            .map(|(_, item)| item)
            .unwrap_or_else(|| panic!("no part {part} in {row}"))
    }

    /// Types `text` into a row's field and presses Return.
    fn type_into(&self, row: &str, text: &str) {
        self.driver.click(&self.part(row, "field"));
        // Replace what the field holds (a port starts as "0").
        self.driver.key(Keysym('a' as u32), CONTROL);
        self.driver.type_text(text);
        self.driver.key(Keysym::RETURN, 0);
    }

    /// A tap on a row's control (a toggle).
    fn tap(&self, row: &str) {
        let control = self
            .view
            .row(row)
            .expect("the row")
            .control()
            .cloned()
            .unwrap();
        self.driver.click(control.item());
    }

    fn shown(&self, row: &str) -> bool {
        self.view.row(row).is_some_and(|row| row.shown().get())
    }
}

#[test]
fn the_mode_group_and_the_configuration_url_write_through_their_controls() {
    let fx = Fx::start();
    assert!(!fx.shown("/system/proxy/autoconfig-url"));
    // Automatic is the second segment of the group.
    fx.driver.click(&fx.part("/system/proxy/mode", "segment1"));
    assert_eq!(
        fx.value("/system/proxy/mode"),
        Variant::String("auto".into())
    );
    assert!(
        fx.shown("/system/proxy/autoconfig-url"),
        "the URL shows for Automatic"
    );
    fx.type_into(
        "/system/proxy/autoconfig-url",
        "http://wpad.example/proxy.pac",
    );
    assert_eq!(
        fx.value("/system/proxy/autoconfig-url"),
        Variant::String("http://wpad.example/proxy.pac".into())
    );
    fx.driver.click(&fx.part("/system/proxy/mode", "segment0"));
    assert_eq!(
        fx.value("/system/proxy/mode"),
        Variant::String("none".into())
    );
    assert!(!fx.shown("/system/proxy/autoconfig-url"));
}

#[test]
fn the_four_hosts_and_ports_write_through_their_fields_and_steppers() {
    let fx = Fx::start();
    fx.driver.click(&fx.part("/system/proxy/mode", "segment2"));
    assert_eq!(
        fx.value("/system/proxy/mode"),
        Variant::String("manual".into())
    );
    // The HTTP proxy shows; the others wait for "Use the HTTP proxy for everything" to go off.
    fx.type_into("/system/proxy/http/host", "proxy.example");
    assert_eq!(
        fx.value("/system/proxy/http/host"),
        Variant::String("proxy.example".into())
    );
    fx.type_into("/system/proxy/http/port", "8080");
    assert_eq!(fx.value("/system/proxy/http/port"), Variant::Int32(8080));
    // The stepper's buttons step by one.
    fx.driver
        .click(&fx.part("/system/proxy/http/port", "increment"));
    assert_eq!(fx.value("/system/proxy/http/port"), Variant::Int32(8081));
    fx.driver
        .click(&fx.part("/system/proxy/http/port", "decrement"));
    fx.driver
        .click(&fx.part("/system/proxy/http/port", "decrement"));
    assert_eq!(fx.value("/system/proxy/http/port"), Variant::Int32(8079));
    assert!(!fx.shown("/system/proxy/https/host"));
    // GNOME's default uses the HTTP proxy for everything: switching it off shows the other protocols.
    assert_eq!(
        fx.value("/system/proxy/use-same-proxy"),
        Variant::Boolean(true)
    );
    fx.tap("/system/proxy/use-same-proxy");
    assert_eq!(
        fx.value("/system/proxy/use-same-proxy"),
        Variant::Boolean(false)
    );
    for (protocol, host, port) in [
        ("https", "secure.example", 8443),
        ("ftp", "ftp.example", 2121),
        ("socks", "socks.example", 1080),
    ] {
        let host_row = format!("/system/proxy/{protocol}/host");
        let port_row = format!("/system/proxy/{protocol}/port");
        assert!(fx.shown(&host_row) && fx.shown(&port_row), "{protocol}");
        fx.type_into(&host_row, host);
        fx.type_into(&port_row, &port.to_string());
        assert_eq!(
            fx.value(&host_row),
            Variant::String(host.into()),
            "{protocol}"
        );
        assert_eq!(fx.value(&port_row), Variant::Int32(port), "{protocol}");
    }
    // And the same toggle back on hides them again.
    fx.tap("/system/proxy/use-same-proxy");
    assert!(!fx.shown("/system/proxy/socks/host"));
}

#[test]
fn http_authentication_shows_its_user_and_password_and_writes_them() {
    let fx = Fx::start();
    fx.driver.click(&fx.part("/system/proxy/mode", "segment2"));
    assert!(!fx.shown("/system/proxy/http/authentication-user"));
    fx.tap("/system/proxy/http/use-authentication");
    assert_eq!(
        fx.value("/system/proxy/http/use-authentication"),
        Variant::Boolean(true)
    );
    assert!(fx.shown("/system/proxy/http/authentication-user"));
    assert!(fx.shown("/system/proxy/http/authentication-password"));
    fx.type_into("/system/proxy/http/authentication-user", "alice");
    assert_eq!(
        fx.value("/system/proxy/http/authentication-user"),
        Variant::String("alice".into())
    );
    fx.type_into("/system/proxy/http/authentication-password", "hunter2");
    assert_eq!(
        fx.value("/system/proxy/http/authentication-password"),
        Variant::String("hunter2".into())
    );
    // The password is never in the layout report.
    let report = fx
        .view
        .row("/system/proxy/http/authentication-password")
        .unwrap()
        .report()
        .to_string();
    assert!(
        !report.contains("hunter2") && report.contains("••••"),
        "{report}"
    );
}

#[test]
fn ignore_hosts_is_a_list_that_takes_new_entries() {
    let fx = Fx::start();
    fx.driver.click(&fx.part("/system/proxy/mode", "segment2"));
    // GNOME's default list (the schema's) is what the control starts with.
    assert_eq!(
        fx.value("/system/proxy/ignore-hosts"),
        Variant::string_array(&["localhost", "127.0.0.0/8", "::1"])
    );
    fx.driver
        .click(&fx.part("/system/proxy/ignore-hosts", "add"));
    fx.driver.type_text("*.internal.example");
    fx.driver.key(Keysym::RETURN, 0);
    assert_eq!(
        fx.value("/system/proxy/ignore-hosts"),
        Variant::string_array(&["localhost", "127.0.0.0/8", "::1", "*.internal.example"])
    );
}
