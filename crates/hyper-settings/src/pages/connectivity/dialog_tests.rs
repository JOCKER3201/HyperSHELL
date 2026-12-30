// hyper-shell, no QML counterpart: tests of the connectivity pages' dialogs on a headless window with the real
// overlay, over fake services on private buses: the hidden network's dialog, a network's details, a profile's
// settings (Wi-Fi details and the Wired page) and a Bluetooth device's details. Each test operates the dialog as a
// user does (taps, typing) and reads what the fake service recorded. Expected values come from NetworkManager's and
// BlueZ's interface descriptions the fakes are written from (`nm-settings-dbus(5)` key names and types).
//
// Owner: settings-connectivity.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use hypertk::Item;
use hypertk::a11y::{Role, States};
use hypertk_dbus::testing::PrivateBus;
use hypertk_dbus::zvariant::{OwnedValue, Value};

use super::*;
use crate::frame::overlay::OverlayKind;
use crate::frame::page_view::PageView;
use crate::page::PageContext;
use crate::pages::connectivity::fake_bluez::{self as bluez, FakeBluez};
use crate::pages::connectivity::fake_modem::{self as modem, FakeModem};
use crate::pages::connectivity::fake_nm::{self as nm, FakeNm};
use crate::pages::connectivity::fake_obex::{self as obex_fake, Ending, FakeObex};
use crate::pages::connectivity::test_support::{
    Driver, bus_tag, event_loop, find, find_all, find_described, find_role, page_on,
    page_on_session, press, run_for, run_until,
};

/// Puts a page view into the window with a size, so that it is laid out and can be tapped.
fn attach(env: &Env, view: &PageView) {
    env.driver.window.content_item().add_child(view.item());
    view.item().width.set(1000.0);
    view.item().height.set(900.0);
}

fn page_of(id: &str) -> PageSpec {
    pages()
        .into_iter()
        .find(|page| page.id == id)
        .expect("a page of the module")
}

/// A headless window, a private bus with the fake NetworkManager, and the page context on them.
struct Env {
    event_loop: hypertk::core::EventLoop,
    driver: Driver,
    page: Rc<PageContext>,
    fake: FakeNm,
    _bus: PrivateBus,
}

impl Env {
    fn start(tag: &str) -> Option<Env> {
        let (window, base) = crate::testing::context(1000.0, 900.0);
        let Some(bus) = PrivateBus::start(&bus_tag()) else {
            println!("skipped: dbus-daemon not found");
            return None;
        };
        let fake = FakeNm::start(&bus);
        let page = page_on(Some(&bus), None, &base, tag);
        Some(Env {
            event_loop: event_loop(),
            driver: Driver::new(window),
            page,
            fake,
            _bus: bus,
        })
    }

    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        run_until(&self.event_loop, Duration::from_secs(20), what, done);
        self.driver.frame();
    }

    /// The window's overlay (the open dialog's items).
    fn overlay(&self) -> Item {
        self.page.overlay.item().clone()
    }

    fn dialog_open(&self) -> bool {
        self.page.overlay.kind() == OverlayKind::Dialog
    }

    /// Types `text` into the field named `name` of the open dialog.
    fn fill(&self, name: &str, text: &str) {
        let field = find(&self.overlay(), name).unwrap_or_else(|| panic!("no field {name}"));
        self.driver.click(&field);
        self.driver.type_text(text);
    }

    fn click(&self, name: &str) {
        let item = find(&self.overlay(), name).unwrap_or_else(|| panic!("no item {name}"));
        self.driver.click(&item);
    }
}

fn nm_text(settings: &nm::SettingsMap, section: &str, key: &str) -> Option<String> {
    settings
        .get(section)?
        .get(key)
        .and_then(|value| value.downcast_ref::<&str>().ok().map(str::to_owned))
}

// ---- the hidden network ------------------------------------------------------------------------------------------

/// The Wi-Fi page over the fake, with its networks drawn.
fn wifi_view(env: &Env) -> Rc<PageView> {
    let view = PageView::new(&env.page, &page_of("network/wifi"));
    env.wait("the Wi-Fi page", || view.available());
    // Six visible networks, and the saved one's row in Known networks has a details button too.
    env.wait("the networks", || {
        find_all(view.item(), "Network details").len() == 7
    });
    view
}

fn open_hidden_dialog(env: &Env, view: &PageView) {
    let button = find(view.row("network/wifi/hidden").unwrap().item(), "Connect…")
        .expect("the row's button");
    press(&button);
    env.wait("the dialog", || {
        env.dialog_open() && find(&env.overlay(), "Network name").is_some()
    });
}

#[test]
fn a_hidden_wpa3_network_is_joined_through_the_dialog() {
    let Some(env) = Env::start("dialog-hidden") else {
        return;
    };
    let view = wifi_view(&env);
    open_hidden_dialog(&env, &view);
    env.fill("Network name", "Secret Net");
    env.click("WPA3 Personal");
    env.fill("Password", "correct horse");
    assert!(env.page.overlay.activate("Connect"));
    env.wait("the activation", || {
        env.fake.count("ActivateConnection") == 1
    });
    let (settings,): (nm::SettingsMap,) = env.fake.calls_of("AddConnection")[0].args();
    assert_eq!(
        nm_text(&settings, "802-11-wireless-security", "key-mgmt").as_deref(),
        Some("sae")
    );
    assert_eq!(
        nm_text(&settings, "802-11-wireless-security", "psk").as_deref(),
        Some("correct horse")
    );
    let ssid: Vec<u8> = settings["802-11-wireless"]["ssid"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(ssid, b"Secret Net");
    assert!(bool::try_from(settings["802-11-wireless"]["hidden"].try_clone().unwrap()).unwrap());
}

#[test]
fn an_open_hidden_network_is_chosen_by_its_security_not_by_leaving_the_password_empty() {
    let Some(env) = Env::start("dialog-hidden-open") else {
        return;
    };
    let view = wifi_view(&env);
    open_hidden_dialog(&env, &view);
    env.fill("Network name", "Open Net");
    env.click("None");
    // The password field is gone for an open network.
    assert!(
        !find(&env.overlay(), "Password")
            .unwrap()
            .effective_visible()
    );
    assert!(env.page.overlay.activate("Connect"));
    env.wait("the activation", || {
        env.fake.count("ActivateConnection") == 1
    });
    let (settings,): (nm::SettingsMap,) = env.fake.calls_of("AddConnection")[0].args();
    assert!(!settings.contains_key("802-11-wireless-security"));
}

#[test]
fn the_hidden_dialog_says_what_is_missing_and_connects_to_nothing() {
    let Some(env) = Env::start("dialog-hidden-missing") else {
        return;
    };
    let view = wifi_view(&env);
    // No name.
    open_hidden_dialog(&env, &view);
    assert!(env.page.overlay.activate("Connect"));
    env.wait("the message", || {
        env.page.overlay.snackbar_text().as_deref() == Some("Enter the name of the network.")
    });
    // A name, WPA2 selected from the start, no password.
    open_hidden_dialog(&env, &view);
    env.fill("Network name", "Net");
    assert!(env.page.overlay.activate("Connect"));
    env.wait("the message", || {
        env.page.overlay.snackbar_text().as_deref() == Some("Enter the password of the network.")
    });
    // Cancel says nothing and connects to nothing.
    open_hidden_dialog(&env, &view);
    env.fill("Network name", "Net");
    assert!(env.page.overlay.activate("Cancel"));
    run_for(&env.event_loop, Duration::from_millis(300));
    assert_eq!(env.fake.count("AddConnection"), 0);
    assert_eq!(env.fake.count("ActivateConnection"), 0);
}

// ---- a network's details -----------------------------------------------------------------------------------------

/// Gives wlan0 an IPv6 address and name servers, as the page reads them for the connected network.
fn give_wlan0_ip_details(fake: &FakeNm) {
    let ip6 = "/org/freedesktop/NetworkManager/IP6Config/1";
    let address: HashMap<String, OwnedValue> = HashMap::from([
        ("address".to_owned(), nm::s("fd00::23")),
        ("prefix".to_owned(), nm::v(64u32)),
    ]);
    fake.add_object(
        ip6,
        std::collections::BTreeMap::from([(
            "org.freedesktop.NetworkManager.IP6Config".to_owned(),
            nm::props(vec![(
                "AddressData",
                OwnedValue::try_from(Value::new(vec![address])).unwrap(),
            )]),
        )]),
    );
    fake.set_property(&nm::device(2), nm::DEVICE, "Ip6Config", nm::op(ip6));
    let dns4: Vec<HashMap<String, OwnedValue>> = vec![HashMap::from([(
        "address".to_owned(),
        nm::s("192.168.1.53"),
    )])];
    fake.set_property(
        &nm::ip4(1),
        nm::IP4,
        "NameserverData",
        OwnedValue::try_from(Value::new(dns4)).unwrap(),
    );
}

fn open_details_of_the_first_network(env: &Env, view: &PageView) {
    let button = find_all(view.item(), "Network details")
        .into_iter()
        .next()
        .expect("the first network's button");
    press(&button);
    env.wait("the details", || {
        env.dialog_open() && find(&env.overlay(), "Signal strength").is_some()
    });
}

#[test]
fn the_details_dialog_of_the_connected_network_shows_its_ipv6_address_and_dns() {
    let Some(env) = Env::start("dialog-details") else {
        return;
    };
    give_wlan0_ip_details(&env.fake);
    let view = wifi_view(&env);
    open_details_of_the_first_network(&env, &view);
    for title in [
        "Status",
        "Signal strength",
        "Security",
        "IP address",
        "Gateway",
        "Hardware address",
        "Connect automatically",
    ] {
        assert!(find(&env.overlay(), title).is_some(), "no row {title}");
    }
    // The IPv6 address and the name servers come from the manager's IP objects, a moment later.
    env.wait("the IPv6 address", || {
        find_described(&env.overlay(), "fd00::23/64").is_some()
    });
    assert!(find(&env.overlay(), "IPv6 address").is_some());
    assert!(find_described(&env.overlay(), "192.168.1.53").is_some());
    // The saved profile's own settings follow the facts.
    for title in [
        "Metered connection",
        "Available to other users",
        "IPv4",
        "IPv6",
        "Cloned hardware address",
    ] {
        assert!(find(&env.overlay(), title).is_some(), "no row {title}");
    }
}

#[test]
fn the_details_dialog_switches_autoconnect_in_the_profile() {
    let Some(env) = Env::start("dialog-details-auto") else {
        return;
    };
    let view = wifi_view(&env);
    open_details_of_the_first_network(&env, &view);
    let row = find(&env.overlay(), "Connect automatically").expect("the row");
    let switch = find_role(&row, Role::Switch, None).expect("its switch");
    press(&switch);
    env.wait("the update", || env.fake.count("Update") == 1);
    assert_eq!(env.fake.calls_of("Update")[0].path, nm::profile(1));
    let (settings,): (nm::SettingsMap,) = env.fake.calls_of("Update")[0].args();
    assert_eq!(
        bool::try_from(settings["connection"]["autoconnect"].try_clone().unwrap()).ok(),
        Some(false)
    );
}

#[test]
fn the_details_dialog_forgets_the_network_after_a_confirmation() {
    let Some(env) = Env::start("dialog-details-forget") else {
        return;
    };
    let view = wifi_view(&env);
    open_details_of_the_first_network(&env, &view);
    assert!(env.page.overlay.activate("Forget"));
    // The confirmation comes on the next turn of the loop.
    env.wait("the confirmation", || {
        env.dialog_open() && find(&env.overlay(), "Forget network").is_some()
    });
    assert_eq!(
        env.fake.count("Delete"),
        0,
        "nothing is deleted before the answer"
    );
    assert!(env.page.overlay.activate("Forget"));
    env.wait("the deletion", || env.fake.count("Delete") == 1);
    assert_eq!(env.fake.calls_of("Delete")[0].path, nm::profile(1));
}

#[test]
fn the_details_dialog_of_a_saved_network_shows_its_join_code() {
    let Some(env) = Env::start("dialog-details-code") else {
        return;
    };
    env.fake.set_secrets(
        &nm::profile(1),
        "802-11-wireless-security",
        nm::settings(vec![(
            "802-11-wireless-security",
            vec![("psk", nm::s("home-pass"))],
        )]),
    );
    let view = wifi_view(&env);
    open_details_of_the_first_network(&env, &view);
    assert!(env.page.overlay.activate("Show QR code"));
    // The code's dialog comes on the next turn of the loop, titled with the network.
    env.wait("the code", || {
        env.dialog_open() && find(&env.overlay(), "QR code to join the network").is_some()
    });
    assert!(find(&env.overlay(), "Home").is_some());
    assert!(
        env.fake.count("GetSecrets") >= 1,
        "the password was read from NetworkManager"
    );
    // A network that is not saved has no such button.
    env.page.overlay.dismiss();
    env.wait("the dialog gone", || !env.dialog_open());
    let second = find_all(view.item(), "Network details")
        .into_iter()
        .nth(1)
        .expect("a second network");
    press(&second);
    env.wait("the details", || {
        env.dialog_open() && find(&env.overlay(), "Signal strength").is_some()
    });
    assert!(
        !env.page
            .overlay
            .entries()
            .iter()
            .any(|(label, _)| label == "Show QR code")
    );
}

#[test]
fn declining_the_confirmation_forgets_nothing() {
    let Some(env) = Env::start("dialog-details-keep") else {
        return;
    };
    let view = wifi_view(&env);
    open_details_of_the_first_network(&env, &view);
    assert!(env.page.overlay.activate("Forget"));
    env.wait("the confirmation", || {
        env.dialog_open() && find(&env.overlay(), "Forget network").is_some()
    });
    assert!(env.page.overlay.activate("Cancel"));
    run_for(&env.event_loop, Duration::from_millis(300));
    assert_eq!(env.fake.count("Delete"), 0);
}

/// A saved network that no access point announces (out of range), last used `days` days ago.
fn add_gone_profile(env: &Env, days: u64) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    env.fake.add_profile(
        7,
        nm::settings(vec![
            (
                "connection",
                vec![
                    ("id", nm::s("Gone")),
                    ("uuid", nm::s(&nm::uuid(70))),
                    ("type", nm::s("802-11-wireless")),
                    ("timestamp", nm::v(now - days * 86_400)),
                ],
            ),
            (
                "802-11-wireless",
                vec![("ssid", nm::ay(b"Gone")), ("mode", nm::s("infrastructure"))],
            ),
        ]),
    );
}

#[test]
fn a_saved_network_out_of_range_opens_its_details_from_the_known_networks_list() {
    let Some(env) = Env::start("dialog-known-details") else {
        return;
    };
    add_gone_profile(&env, 3);
    let view = PageView::new(&env.page, &page_of("network/wifi"));
    env.wait("the Wi-Fi page", || view.available());
    env.wait("the saved networks", || {
        find_all(view.item(), "Network details").len() == 8
    });
    // The row's own activation, not a visible network's button.
    let row = find(view.item(), "Gone").expect("the saved network's row");
    press(&row);
    env.wait("the details", || {
        env.dialog_open() && find(&env.overlay(), "Last used").is_some()
    });
    assert!(find_described(&env.overlay(), "3 days ago").is_some());
    assert!(find_described(&env.overlay(), "Saved • Out of range").is_some());
    // No signal: nothing sees it. The profile's own settings are all there.
    assert!(find(&env.overlay(), "Signal strength").is_none());
    for title in [
        "Connect automatically",
        "Metered connection",
        "Available to other users",
        "IPv4",
        "IPv6",
        "Cloned hardware address",
    ] {
        assert!(find(&env.overlay(), title).is_some(), "no row {title}");
    }
    // Its switch writes into its profile.
    let row = find(&env.overlay(), "Connect automatically").expect("the row");
    press(&find_role(&row, Role::Switch, None).expect("its switch"));
    env.wait("the update", || env.fake.count("Update") == 1);
    assert_eq!(env.fake.calls_of("Update")[0].path, nm::profile(7));
}

#[test]
fn a_saved_network_out_of_range_is_forgotten_from_its_details_after_a_confirmation() {
    let Some(env) = Env::start("dialog-known-forget") else {
        return;
    };
    add_gone_profile(&env, 1);
    let view = PageView::new(&env.page, &page_of("network/wifi"));
    env.wait("the Wi-Fi page", || view.available());
    env.wait("the saved networks", || {
        find_all(view.item(), "Network details").len() == 8
    });
    // The Known networks list is after the six visible ones: its second button is the Gone row's (Home sorts first
    // as in range, then Gone).
    let button = find_all(view.item(), "Network details")
        .into_iter()
        .nth(7)
        .expect("the Gone row's button");
    press(&button);
    env.wait("the details", || {
        env.dialog_open() && find(&env.overlay(), "Last used").is_some()
    });
    assert!(find_described(&env.overlay(), "Yesterday").is_some());
    assert!(env.page.overlay.activate("Forget"));
    env.wait("the confirmation", || {
        env.dialog_open() && find(&env.overlay(), "Forget network").is_some()
    });
    assert_eq!(env.fake.count("Delete"), 0);
    assert!(env.page.overlay.activate("Forget"));
    env.wait("the deletion", || env.fake.count("Delete") == 1);
    assert_eq!(env.fake.calls_of("Delete")[0].path, nm::profile(7));
}

#[test]
fn the_details_of_a_connected_saved_network_say_when_it_was_last_used() {
    let Some(env) = Env::start("dialog-last-used") else {
        return;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut settings = env.fake.profile_settings(&nm::profile(1)).expect("Home");
    settings
        .get_mut("connection")
        .unwrap()
        .insert("timestamp".to_owned(), nm::v(now - 2 * 3600));
    env.fake.update_profile(&nm::profile(1), settings);
    let view = wifi_view(&env);
    open_details_of_the_first_network(&env, &view);
    env.wait("the row", || {
        find_described(&env.overlay(), "2 hours ago").is_some()
    });
    assert!(find(&env.overlay(), "Last used").is_some());
    // What DMS's rows show of the network and the adapter.
    for title in ["Mode", "Interface"] {
        assert!(find(&env.overlay(), title).is_some(), "no row {title}");
    }
}

// ---- a profile's settings ----------------------------------------------------------------------------------------

/// The Wired page over the fake and its settings dialog open.
fn open_wired_settings(env: &Env) -> Rc<PageView> {
    let view = PageView::new(&env.page, &page_of("network/wired"));
    env.wait("the Wired page", || view.available());
    env.wait("the card", || {
        find(view.item(), "Connection settings").is_some()
    });
    press(&find(view.item(), "Connection settings").unwrap());
    env.wait("the settings dialog", || {
        env.dialog_open() && find(&env.overlay(), "Metered connection").is_some()
    });
    view
}

/// The row of the open dialog named `title`: its "Change…" button.
fn change_button(env: &Env, title: &str) -> Item {
    let row = find(&env.overlay(), title).unwrap_or_else(|| panic!("no row {title}"));
    find(&row, "Change…").unwrap_or_else(|| panic!("no button in {title}"))
}

/// Waits for the form that a "Change…" press opens (it comes on the next turn of the loop).
fn wait_for_form(env: &Env, title: &str) {
    env.wait("the form", || {
        env.dialog_open() && find(&env.overlay(), title).is_some()
    });
}

fn profile_settings(env: &Env) -> nm::SettingsMap {
    env.fake
        .profile_settings(&nm::profile(2))
        .expect("the wired profile")
}

/// Waits until the wired profile holds `key` of `section` (the fake records a call a moment before it stores it).
fn wait_for_key(env: &Env, section: &str, key: &str) {
    env.wait("the profile", || {
        profile_settings(env)
            .get(section)
            .is_some_and(|keys| keys.contains_key(key))
    });
}

#[test]
fn the_metered_setting_is_chosen_in_a_form_and_saved_in_the_profile() {
    let Some(env) = Env::start("dialog-metered") else {
        return;
    };
    let _view = open_wired_settings(&env);
    press(&change_button(&env, "Metered connection"));
    // The chips of the form (the dialog of the profile has none).
    wait_for_form(&env, "Automatic");
    env.click("Yes");
    assert!(env.page.overlay.activate("Save"));
    env.wait("the update", || env.fake.count("Update") == 1);
    wait_for_key(&env, "connection", "metered");
    assert_eq!(
        profile_settings(&env)["connection"]["metered"]
            .downcast_ref::<i32>()
            .ok(),
        Some(1)
    );
    // The dialog of the profile is shown again, with the new value.
    env.wait("the dialog again", || {
        env.dialog_open() && find_described(&env.overlay(), "Yes").is_some()
    });
}

#[test]
fn a_manual_ipv4_configuration_is_typed_checked_and_saved() {
    let Some(env) = Env::start("dialog-ipv4") else {
        return;
    };
    let _view = open_wired_settings(&env);
    // Rows in order: metered, users, IPv4, IPv6, cloned address: the second "Change…" is IPv4's.
    press(&change_button(&env, "IPv4"));
    wait_for_form(&env, "IPv4 settings");
    env.click("Manual");
    // An address that is none is refused with the sentence that says so, before anything is written.
    env.fill("Address", "10.0.0.999");
    env.fill("Prefix length or netmask", "24");
    assert!(env.page.overlay.activate("Save"));
    env.wait("the message", || {
        env.page.overlay.snackbar_text().as_deref() == Some("Enter an IPv4 address.")
    });
    assert_eq!(env.fake.count("Update"), 0);
    // Again, right this time.
    env.wait("the dialog again", || {
        env.dialog_open() && find(&env.overlay(), "Metered connection").is_some()
    });
    press(&change_button(&env, "IPv4"));
    wait_for_form(&env, "IPv4 settings");
    env.click("Manual");
    env.fill("Address", "10.0.0.7");
    env.fill("Prefix length or netmask", "255.255.255.0");
    env.fill("Gateway", "10.0.0.1");
    env.fill("DNS servers", "9.9.9.9, 1.1.1.1");
    assert!(env.page.overlay.activate("Save"));
    env.wait("the update", || env.fake.count("Update") == 1);
    wait_for_key(&env, "ipv4", "ignore-auto-dns");
    let settings = profile_settings(&env);
    assert_eq!(
        nm_text(&settings, "ipv4", "method").as_deref(),
        Some("manual")
    );
    assert_eq!(
        nm_text(&settings, "ipv4", "gateway").as_deref(),
        Some("10.0.0.1")
    );
    let addresses: Vec<HashMap<String, OwnedValue>> = settings["ipv4"]["address-data"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(addresses.len(), 1);
    assert_eq!(
        String::try_from(addresses[0]["address"].try_clone().unwrap()).unwrap(),
        "10.0.0.7"
    );
    assert_eq!(
        u32::try_from(addresses[0]["prefix"].try_clone().unwrap()).unwrap(),
        24
    );
    let dns: Vec<String> = settings["ipv4"]["dns-data"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(dns, ["9.9.9.9", "1.1.1.1"]);
    assert_eq!(
        bool::try_from(settings["ipv4"]["ignore-auto-dns"].try_clone().unwrap()).ok(),
        Some(true)
    );
}

#[test]
fn ipv6_can_be_switched_off() {
    let Some(env) = Env::start("dialog-ipv6") else {
        return;
    };
    let _view = open_wired_settings(&env);
    press(&change_button(&env, "IPv6"));
    wait_for_form(&env, "IPv6 settings");
    env.click("Disabled");
    assert!(env.page.overlay.activate("Save"));
    env.wait("the update", || env.fake.count("Update") == 1);
    wait_for_key(&env, "ipv6", "method");
    assert_eq!(
        nm_text(&profile_settings(&env), "ipv6", "method").as_deref(),
        Some("disabled")
    );
}

#[test]
fn the_cloned_hardware_address_is_a_keyword_or_a_typed_address() {
    let Some(env) = Env::start("dialog-mac") else {
        return;
    };
    let _view = open_wired_settings(&env);
    press(&change_button(&env, "Cloned hardware address"));
    wait_for_form(&env, "Given");
    env.click("Given");
    env.fill("Hardware address", "02:00:00:00:00:77");
    assert!(env.page.overlay.activate("Save"));
    env.wait("the update", || env.fake.count("Update") == 1);
    wait_for_key(&env, "802-3-ethernet", "cloned-mac-address");
    assert_eq!(
        nm_text(
            &profile_settings(&env),
            "802-3-ethernet",
            "cloned-mac-address"
        )
        .as_deref(),
        Some("02:00:00:00:00:77")
    );
}

#[test]
fn availability_to_other_users_limits_the_profile_to_the_user() {
    let Some(env) = Env::start("dialog-users") else {
        return;
    };
    let _view = open_wired_settings(&env);
    let row = find(&env.overlay(), "Available to other users").expect("the row");
    press(&find_role(&row, Role::Switch, None).expect("its switch"));
    env.wait("the update", || env.fake.count("Update") == 1);
    wait_for_key(&env, "connection", "permissions");
    let permissions: Vec<String> = profile_settings(&env)["connection"]["permissions"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(permissions, ["user:user:"]);
    // Back to everyone: the key goes.
    env.wait("the row following", || {
        let row = find(&env.overlay(), "Available to other users").expect("the row");
        let switch = find_role(&row, Role::Switch, None).expect("its switch");
        !switch
            .accessible()
            .states
            .get_untracked()
            .contains(States::CHECKED)
    });
    let row = find(&env.overlay(), "Available to other users").expect("the row");
    press(&find_role(&row, Role::Switch, None).expect("its switch"));
    env.wait("the second update", || env.fake.count("Update") == 2);
    env.wait("the profile", || {
        !profile_settings(&env)["connection"].contains_key("permissions")
    });
}

#[test]
fn the_wired_settings_switch_connect_automatically_in_the_profile() {
    let Some(env) = Env::start("dialog-wired-auto") else {
        return;
    };
    let _view = open_wired_settings(&env);
    let row = find(&env.overlay(), "Connect automatically").expect("the cable's own row");
    press(&find_role(&row, Role::Switch, None).expect("its switch"));
    env.wait("the update", || env.fake.count("Update") == 1);
    wait_for_key(&env, "connection", "autoconnect");
    assert_eq!(
        bool::try_from(
            profile_settings(&env)["connection"]["autoconnect"]
                .try_clone()
                .unwrap()
        )
        .ok(),
        Some(false)
    );
    assert_eq!(env.fake.calls_of("Update")[0].path, nm::profile(2));
}

/// The 802.1X row of the open settings dialog: its "Change…" or "Turn off" button.
fn dot1x_button(env: &Env, label: &str) -> Item {
    let row = find(&env.overlay(), "802.1X security").expect("the 802.1X row");
    find(&row, label).unwrap_or_else(|| panic!("no {label} button"))
}

#[test]
fn a_cables_802_1x_security_is_asked_in_the_form_saved_in_the_profile_and_turned_off_again() {
    let Some(env) = Env::start("dialog-wired-dot1x") else {
        return;
    };
    let _view = open_wired_settings(&env);
    assert!(
        find_described(&env.overlay(), "Off").is_some(),
        "no 802.1X to begin with"
    );
    assert!(find(&env.overlay(), "Turn off").is_none());
    press(&dot1x_button(&env, "Change…"));
    wait_for_form(&env, "Identity");
    env.fill("Identity", "alice@corp.example");
    env.fill("Password", "s3cret");
    assert!(env.page.overlay.activate("Save"));
    env.wait("the update", || env.fake.count("Update") == 1);
    wait_for_key(&env, "802-1x", "identity");
    let settings = profile_settings(&env);
    assert_eq!(
        nm_text(&settings, "802-1x", "identity").as_deref(),
        Some("alice@corp.example")
    );
    assert_eq!(
        nm_text(&settings, "802-1x", "password").as_deref(),
        Some("s3cret")
    );
    let eap: Vec<String> = settings["802-1x"]["eap"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(eap, ["peap"]);
    assert_eq!(
        nm_text(&settings, "connection", "id").as_deref(),
        Some("Wired connection 1"),
        "the rest of the profile stays"
    );
    // The dialog of the profile is shown again with the method and the identity once the profile is read again.
    env.fake.update_profile(&nm::profile(2), settings);
    env.wait("the row following", || {
        env.dialog_open() && find_described(&env.overlay(), "PEAP • alice@corp.example").is_some()
    });
    // Turn it off: the whole setting goes.
    press(&dot1x_button(&env, "Turn off"));
    env.wait("the second update", || env.fake.count("Update") == 2);
    env.wait("the profile", || {
        !profile_settings(&env).contains_key("802-1x")
    });
}

#[test]
fn the_802_1x_form_of_a_cable_says_what_is_missing_and_saves_nothing() {
    let Some(env) = Env::start("dialog-wired-dot1x-missing") else {
        return;
    };
    let _view = open_wired_settings(&env);
    press(&dot1x_button(&env, "Change…"));
    wait_for_form(&env, "Identity");
    assert!(env.page.overlay.activate("Save"));
    env.wait("the message", || {
        env.page.overlay.snackbar_text().as_deref() == Some("Enter your identity.")
    });
    assert_eq!(env.fake.count("Update"), 0);
}

#[test]
fn a_saved_wired_configuration_has_its_own_connect_automatically_switch() {
    let Some(env) = Env::start("dialog-wired-row-auto") else {
        return;
    };
    let view = wired_profiles_view(&env);
    env.driver.frame();
    let row = find(view.item(), "Lab").expect("the Lab row");
    press(&find_role(&row, Role::Switch, None).expect("its switch"));
    env.wait("the update", || env.fake.count("Update") == 1);
    assert_eq!(env.fake.calls_of("Update")[0].path, nm::profile(6));
    let (settings,): (nm::SettingsMap,) = env.fake.calls_of("Update")[0].args();
    assert_eq!(
        bool::try_from(settings["connection"]["autoconnect"].try_clone().unwrap()).ok(),
        Some(false)
    );
    assert_eq!(
        env.fake.count("ActivateConnection"),
        0,
        "the switch is not a tap on the row"
    );
}

// ---- the Wired page's cards --------------------------------------------------------------------------------------

#[test]
fn the_wired_page_draws_a_summary_and_one_card_per_device() {
    let Some(env) = Env::start("dialog-cards") else {
        return;
    };
    let view = PageView::new(&env.page, &page_of("network/wired"));
    env.wait("the page", || view.available());
    let control = view
        .row("network/wired/devices")
        .and_then(|row| row.control().cloned())
        .expect("the control");
    let list = control
        .parts()
        .into_iter()
        .find(|(name, _)| *name == "list")
        .map(|(_, item)| item)
        .expect("the list part");
    env.wait("the first card", || list.children().len() == 2);
    // A second Ethernet device (not connected): a second card, the summary line stays one.
    let device = nm::device(3);
    env.fake.add_object(
        &device,
        std::collections::BTreeMap::from([(
            nm::DEVICE.to_owned(),
            nm::props(vec![
                ("Interface", nm::s("eth1")),
                ("IpInterface", nm::s("eth1")),
                ("Driver", nm::s("e1000e")),
                ("DeviceType", nm::v(1u32)),
                ("State", nm::v(30u32)),
                ("StateReason", nm::v((0u32, 0u32))),
                ("ActiveConnection", nm::op("/")),
                ("Ip4Config", nm::op("/")),
                ("Managed", nm::v(true)),
                ("Autoconnect", nm::v(true)),
                ("Real", nm::v(true)),
                ("AvailableConnections", nm::ao(&[])),
                ("HwAddress", nm::s("02:00:00:00:00:09")),
            ]),
        )]),
    );
    env.fake.set_property(
        nm::NM,
        nm::MANAGER,
        "Devices",
        nm::ao(&[nm::device(1), nm::device(2), device]),
    );
    env.wait("the second card", || list.children().len() == 3);
    let titles: Vec<String> = list
        .children()
        .iter()
        .skip(1)
        .map(|card| {
            find_role(card, Role::Unknown, Some("Wired (eth0)"))
                .is_some()
                .to_string()
        })
        .collect();
    assert_eq!(titles.len(), 2);
    assert!(find(&list, "Wired (eth0)").is_some() && find(&list, "Wired (eth1)").is_some());
    // The cards are groups of their own: each holds its device's rows only.
    let cards = list.children();
    assert!(find(&cards[1], "Wired (eth0)").is_some() && find(&cards[1], "Wired (eth1)").is_none());
    assert!(find(&cards[2], "Wired (eth1)").is_some() && find(&cards[2], "Wired (eth0)").is_none());
}

// ---- the Wired page's layout and saved configurations ----------------------------------------------------------------

#[test]
fn the_wired_summary_line_is_drawn_whole_clear_of_the_corner_and_above_the_cards() {
    let Some(env) = Env::start("dialog-wired-layout") else {
        return;
    };
    let view = PageView::new(&env.page, &page_of("network/wired"));
    attach(&env, &view);
    env.wait("the page", || view.available());
    let list = view
        .row("network/wired/devices")
        .and_then(|row| row.control().cloned())
        .and_then(|control| {
            control
                .parts()
                .into_iter()
                .find(|(name, _)| *name == "list")
                .map(|(_, item)| item)
        })
        .expect("the list part");
    env.wait("the card", || list.children().len() == 2);
    env.driver.frame();
    hypertk::settle();
    env.driver.frame();
    let strip = list.children()[0].clone();
    let summary = strip.children()[0].clone();
    let (outer, line, card) = (
        list.window_bounds(),
        summary.window_bounds(),
        list.children()[1].window_bounds(),
    );
    // The text starts inside the row's padding, not at the section's edge where its rounded corner clips it ...
    assert!(
        line.x >= outer.x + 16.0,
        "the line starts at {} in a list that starts at {}",
        line.x,
        outer.x
    );
    // ... it is whole inside the list's width and height ...
    assert!(line.right() <= outer.right() && line.width > 0.0 && line.height > 0.0);
    assert!(line.y >= outer.y + 8.0, "a gap above the line");
    // ... and the first card begins below it.
    assert!(card.y >= line.bottom(), "the card is under the line");
    assert!(
        card.y - line.bottom() >= 4.0,
        "a gap between the line and the card"
    );
}

/// The Wired page over the fake with a second profile (`Lab`, bound to eth0) saved.
fn wired_profiles_view(env: &Env) -> Rc<PageView> {
    env.fake.add_profile(
        6,
        nm::settings(vec![(
            "connection",
            vec![
                ("id", nm::s("Lab")),
                ("uuid", nm::s(&nm::uuid(6))),
                ("type", nm::s("802-3-ethernet")),
                ("interface-name", nm::s("eth0")),
            ],
        )]),
    );
    let view = PageView::new(&env.page, &page_of("network/wired"));
    attach(env, &view);
    env.wait("the page", || view.available());
    env.wait("the saved configurations", || {
        find_all(view.item(), "Remove configuration").len() == 2
    });
    view
}

#[test]
fn a_saved_wired_configuration_is_activated_by_a_tap_on_its_row() {
    let Some(env) = Env::start("dialog-wired-activate") else {
        return;
    };
    let view = wired_profiles_view(&env);
    env.driver.frame();
    let row = find(view.item(), "Lab").expect("the Lab row");
    env.driver.click(&row);
    env.wait("the activation", || {
        env.fake.count("ActivateConnection") == 1
    });
    let (profile, device, _): (
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
    ) = env.fake.calls_of("ActivateConnection")[0].args();
    assert_eq!(
        (profile.as_str(), device.as_str()),
        (nm::profile(6).as_str(), nm::device(1).as_str())
    );
}

#[test]
fn a_saved_wired_configuration_is_removed_after_a_confirmation() {
    let Some(env) = Env::start("dialog-wired-remove") else {
        return;
    };
    let view = wired_profiles_view(&env);
    // The rows are by name: Lab first.
    press(&find_all(view.item(), "Remove configuration")[0]);
    env.wait("the confirmation", || {
        env.dialog_open()
            && find(&env.overlay(), "Remove “Lab”? Its settings are deleted.").is_some()
            || env.dialog_open()
                && find_described(&env.overlay(), "Remove “Lab”? Its settings are deleted.")
                    .is_some()
            || env.dialog_open()
    });
    assert_eq!(
        env.fake.count("Delete"),
        0,
        "nothing is deleted before the answer"
    );
    assert!(env.page.overlay.activate("Remove"));
    env.wait("the deletion", || env.fake.count("Delete") == 1);
    assert_eq!(env.fake.calls_of("Delete")[0].path, nm::profile(6));
}

// ---- the VPN page: delete and import -----------------------------------------------------------------------------

#[test]
fn a_vpn_is_deleted_after_a_confirmation_and_not_without_it() {
    let Some(env) = Env::start("dialog-vpn-delete") else {
        return;
    };
    let view = PageView::new(&env.page, &page_of("network/vpn"));
    env.wait("the page", || view.available());
    env.wait("the profiles", || {
        find_all(view.item(), "Delete VPN").len() == 2
    });
    press(&find_all(view.item(), "Delete VPN")[0]);
    env.wait("the confirmation", || env.dialog_open());
    // Declined: nothing happens.
    assert!(env.page.overlay.activate("Cancel"));
    run_for(&env.event_loop, Duration::from_millis(300));
    assert_eq!(env.fake.count("Delete"), 0);
    press(&find_all(view.item(), "Delete VPN")[0]);
    env.wait("the confirmation again", || env.dialog_open());
    assert!(env.page.overlay.activate("Delete"));
    env.wait("the deletion", || env.fake.count("Delete") == 1);
    assert_eq!(
        env.fake.calls_of("Delete")[0].path,
        nm::profile(3),
        "Work VPN sorts first"
    );
}

#[test]
fn a_wireguard_file_is_imported_through_the_pages_dialog() {
    let Some(env) = Env::start("dialog-vpn-import") else {
        return;
    };
    let view = PageView::new(&env.page, &page_of("network/vpn"));
    env.wait("the page", || view.available());
    let dir = crate::testing::tmp_dir("dialog-wg");
    let file = dir.join("travel.conf");
    std::fs::write(
        &file,
        "[Interface]\nPrivateKey = YAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=\nAddress = 10.8.0.2/24\n\
         [Peer]\nPublicKey = xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=\nAllowedIPs = 0.0.0.0/0\n\
         Endpoint = 203.0.113.7:51820\n",
    )
    .unwrap();
    let button =
        find(view.row("network/vpn/import").unwrap().item(), "Import…").expect("the row's button");
    press(&button);
    env.wait("the dialog", || env.dialog_open());
    // The first field (the file's path; the second is the optional name) has the focus.
    env.driver.type_text(&file.display().to_string());
    assert!(env.page.overlay.activate("Import"));
    env.wait("the new profile", || env.fake.count("AddConnection") == 1);
    let (settings,): (nm::SettingsMap,) = env.fake.calls_of("AddConnection")[0].args();
    assert_eq!(
        nm_text(&settings, "connection", "id").as_deref(),
        Some("travel")
    );
    assert_eq!(
        nm_text(&settings, "connection", "type").as_deref(),
        Some("wireguard")
    );
    assert_eq!(
        env.fake.count("ActivateConnection"),
        0,
        "importing does not connect"
    );
    // A cancelled dialog imports nothing.
    press(&button);
    env.wait("the dialog again", || env.dialog_open());
    assert!(env.page.overlay.activate("Cancel"));
    run_for(&env.event_loop, Duration::from_millis(300));
    assert_eq!(env.fake.count("AddConnection"), 1);
}

// ---- the Mobile page ---------------------------------------------------------------------------------------------

/// The Mobile page over a fake NetworkManager with a modem device and profile and a fake ModemManager.
fn mobile_view(env: &Env) -> (Rc<PageView>, FakeModem) {
    modem::add_modem_device(&env.fake, true);
    let fake = FakeModem::start(&env._bus);
    let view = PageView::new(&env.page, &page_of("network/mobile"));
    attach(env, &view);
    env.wait("the Mobile page", || view.available());
    env.wait("the modem's card", || {
        find(view.item(), "Acme LTE-1").is_some()
    });
    // NetworkManager's device is read too: the card's switch follows it.
    env.wait("the profile", || {
        find(view.item(), "Remove configuration").is_some()
    });
    (view, fake)
}

#[test]
fn the_mobile_page_draws_the_modem_and_its_switch_connects_through_the_profile() {
    let Some(env) = Env::start("dialog-mobile") else {
        return;
    };
    let (view, _modem) = mobile_view(&env);
    for title in [
        "Signal strength",
        "Network",
        "SIM card",
        "Data roaming",
        "Access point name",
        "Network mode",
        "IMEI",
        "Modem",
        "Firmware",
    ] {
        assert!(find(view.item(), title).is_some(), "no row {title}");
    }
    assert!(find_described(view.item(), "Example Mobile • 4G (LTE) • Home network").is_some());
    let row = find(view.item(), "Acme LTE-1").expect("the modem's row");
    press(&find_role(&row, Role::Switch, None).expect("its switch"));
    env.wait("the activation", || {
        env.fake.count("ActivateConnection") == 1
    });
    let (profile, device, _): (
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
    ) = env.fake.calls_of("ActivateConnection")[0].args();
    assert_eq!(
        (profile.as_str(), device.as_str()),
        (nm::profile(8).as_str(), nm::device(3).as_str())
    );
}

#[test]
fn the_mobile_pages_access_point_button_opens_its_form_and_saves_into_the_profile() {
    let Some(env) = Env::start("dialog-mobile-apn") else {
        return;
    };
    let (view, _modem) = mobile_view(&env);
    let row = find(view.item(), "Access point name").expect("the row");
    press(&find(&row, "Change…").expect("its button"));
    env.wait("the form", || {
        env.dialog_open() && find(&env.overlay(), "User name").is_some()
    });
    env.fill("Access point name", "x");
    env.fill("User name", "bob");
    env.fill("Password", "pw");
    assert!(env.page.overlay.activate("Save"));
    env.wait("the update", || env.fake.count("Update") == 1);
    let (settings,): (nm::SettingsMap,) = env.fake.calls_of("Update")[0].args();
    assert_eq!(
        nm_text(&settings, "gsm", "apn").as_deref(),
        Some("internetx")
    );
    assert_eq!(
        nm_text(&settings, "gsm", "username").as_deref(),
        Some("bob")
    );
    assert_eq!(nm_text(&settings, "gsm", "password").as_deref(), Some("pw"));
}

#[test]
fn a_saved_mobile_configuration_is_removed_after_a_confirmation() {
    let Some(env) = Env::start("dialog-mobile-remove") else {
        return;
    };
    let (view, _modem) = mobile_view(&env);
    press(&find(view.item(), "Remove configuration").unwrap());
    env.wait("the confirmation", || env.dialog_open());
    assert_eq!(
        env.fake.count("Delete"),
        0,
        "nothing is deleted before the answer"
    );
    assert!(env.page.overlay.activate("Remove"));
    env.wait("the deletion", || env.fake.count("Delete") == 1);
    assert_eq!(env.fake.calls_of("Delete")[0].path, nm::profile(8));
}

#[test]
fn the_mobile_page_without_modemmanager_says_so() {
    let Some(env) = Env::start("dialog-mobile-absent") else {
        return;
    };
    let view = PageView::new(&env.page, &page_of("network/mobile"));
    attach(&env, &view);
    env.wait("the reason", || {
        !view.available() && find(view.item(), "ModemManager is not running").is_some()
    });
}

// ---- 802.1X (enterprise) Wi-Fi -----------------------------------------------------------------------------------

fn open_enterprise_form(env: &Env, view: &PageView) {
    attach(env, view);
    env.driver.frame();
    let row = find(view.item(), "Corp").expect("the Corp network's row");
    env.driver.click(&row);
    env.wait("the form", || {
        env.dialog_open() && find(&env.overlay(), "Identity").is_some()
    });
}

fn shown(env: &Env, name: &str) -> bool {
    find(&env.overlay(), name).is_some_and(|item| item.effective_visible())
}

#[test]
fn tapping_an_enterprise_network_opens_the_form_and_the_answers_make_the_profile() {
    let Some(env) = Env::start("dialog-eap") else {
        return;
    };
    let view = wifi_view(&env);
    open_enterprise_form(&env, &view);
    // PEAP is first: a password and an outer identity, no certificates of the user's.
    assert!(shown(&env, "Password") && shown(&env, "Anonymous identity"));
    assert!(!shown(&env, "User certificate") && !shown(&env, "Private key"));
    env.fill("Identity", "alice@corp.example");
    env.fill("Password", "s3cret");
    assert!(env.page.overlay.activate("Connect"));
    env.wait("the activation", || {
        env.fake.count("ActivateConnection") == 1
    });
    let (settings,): (nm::SettingsMap,) = env.fake.calls_of("AddConnection")[0].args();
    assert_eq!(
        nm_text(&settings, "802-1x", "identity").as_deref(),
        Some("alice@corp.example")
    );
    assert_eq!(
        nm_text(&settings, "802-1x", "password").as_deref(),
        Some("s3cret")
    );
    assert_eq!(
        nm_text(&settings, "802-11-wireless-security", "key-mgmt").as_deref(),
        Some("wpa-eap")
    );
}

#[test]
fn choosing_tls_swaps_the_password_for_the_users_certificate_and_key() {
    let Some(env) = Env::start("dialog-eap-tls") else {
        return;
    };
    let view = wifi_view(&env);
    open_enterprise_form(&env, &view);
    env.click("TLS");
    assert!(!shown(&env, "Password") && !shown(&env, "Anonymous identity"));
    assert!(
        shown(&env, "User certificate")
            && shown(&env, "Private key")
            && shown(&env, "Private key password")
    );
    // Missing files: the form's own sentence, nothing sent.
    env.fill("Identity", "carol");
    assert!(env.page.overlay.activate("Connect"));
    env.wait("the message", || {
        env.page.overlay.snackbar_text().as_deref()
            == Some("Choose your certificate and private key files.")
    });
    assert_eq!(env.fake.count("AddConnection"), 0);
}

#[test]
fn a_hidden_enterprise_network_goes_through_a_second_dialog() {
    let Some(env) = Env::start("dialog-eap-hidden") else {
        return;
    };
    let view = wifi_view(&env);
    open_hidden_dialog(&env, &view);
    env.fill("Network name", "Secret Corp");
    env.click("WPA & WPA2 Enterprise");
    // No password in this dialog: the EAP dialog asks.
    assert!(
        !find(&env.overlay(), "Password")
            .unwrap()
            .effective_visible()
    );
    assert!(env.page.overlay.activate("Connect"));
    env.wait("the EAP dialog", || {
        env.dialog_open() && find(&env.overlay(), "Identity").is_some()
    });
    env.fill("Identity", "bob");
    env.fill("Password", "pw");
    assert!(env.page.overlay.activate("Connect"));
    env.wait("the activation", || {
        env.fake.count("ActivateConnection") == 1
    });
    let (settings,): (nm::SettingsMap,) = env.fake.calls_of("AddConnection")[0].args();
    assert!(bool::try_from(settings["802-11-wireless"]["hidden"].try_clone().unwrap()).unwrap());
    let ssid: Vec<u8> = settings["802-11-wireless"]["ssid"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(ssid, b"Secret Corp");
    assert_eq!(
        nm_text(&settings, "802-1x", "identity").as_deref(),
        Some("bob")
    );
}

// ---- a Bluetooth device's details --------------------------------------------------------------------------------

struct BtEnv {
    event_loop: hypertk::core::EventLoop,
    driver: Driver,
    page: Rc<PageContext>,
    fake: FakeBluez,
    _bus: PrivateBus,
    /// obexd on a bus of its own, the session bus of the page (`start_with_obexd`).
    obexd: Option<(PrivateBus, FakeObex)>,
}

impl BtEnv {
    fn start(tag: &str) -> Option<BtEnv> {
        let (window, base) = crate::testing::context(1000.0, 900.0);
        let Some(bus) = PrivateBus::start(&bus_tag()) else {
            println!("skipped: dbus-daemon not found");
            return None;
        };
        let fake = FakeBluez::start(&bus);
        let page = page_on(Some(&bus), None, &base, tag);
        Some(BtEnv {
            event_loop: event_loop(),
            driver: Driver::new(window),
            page,
            fake,
            _bus: bus,
            obexd: None,
        })
    }

    /// [`BtEnv::start`] with a fake obexd on the page's session bus.
    fn start_with_obexd(tag: &str, ending: Ending) -> Option<BtEnv> {
        let (window, base) = crate::testing::context(1000.0, 900.0);
        let bus = PrivateBus::start(&bus_tag())?;
        let session = PrivateBus::start(&bus_tag())?;
        let fake = FakeBluez::start(&bus);
        let obexd = FakeObex::start(&session, ending);
        let page = page_on_session(&bus, &session, &base, tag);
        Some(BtEnv {
            event_loop: event_loop(),
            driver: Driver::new(window),
            page,
            fake,
            _bus: bus,
            obexd: Some((session, obexd)),
        })
    }

    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        run_until(&self.event_loop, Duration::from_secs(20), what, done);
        self.driver.frame();
    }

    fn overlay(&self) -> Item {
        self.page.overlay.item().clone()
    }
}

/// Lists the Object Push service among the headphones' services, as a phone does.
fn give_object_push(env: &BtEnv) {
    env.fake.set_property(
        bluez::DEV1,
        bluez::DEVICE,
        "UUIDs",
        bluez::ov(vec![
            "0000110b-0000-1000-8000-00805f9b34fb".to_owned(),
            "00001105-0000-1000-8000-00805f9b34fb".to_owned(),
        ]),
    );
}

#[test]
fn a_devices_details_offer_to_send_a_file_only_when_it_takes_files() {
    let Some(env) = BtEnv::start("dialog-bt-send-offer") else {
        return;
    };
    let view = open_headphones(&env);
    let offers = |env: &BtEnv| {
        env.page
            .overlay
            .entries()
            .iter()
            .any(|(label, _)| label == "Send file…")
    };
    assert!(!offers(&env), "an audio sink takes no files");
    env.page.overlay.dismiss();
    env.wait("the dialog gone", || {
        env.page.overlay.kind() != OverlayKind::Dialog
    });
    // The device now lists the Object Push service: its next details have the button.
    give_object_push(&env);
    env.wait("the service", || {
        run_for(&env.event_loop, Duration::from_millis(50));
        press(&find_all(view.item(), "Device details")[0]);
        env.page.overlay.kind() == OverlayKind::Dialog && offers(&env)
    });
}

#[test]
fn a_file_is_chosen_in_the_dialog_and_sent_through_obexd() {
    let Some(env) = BtEnv::start_with_obexd("dialog-bt-send", Ending::Complete) else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    give_object_push(&env);
    let view = PageView::new(&env.page, &page_of("bluetooth"));
    env.wait("the page", || view.available());
    env.wait("the devices", || {
        find_all(view.item(), "Device details").len() == 2
    });
    press(&find_all(view.item(), "Device details")[0]);
    env.wait("the dialog", || {
        env.page.overlay.kind() == OverlayKind::Dialog
            && env
                .page
                .overlay
                .entries()
                .iter()
                .any(|(label, _)| label == "Send file…")
    });
    assert!(env.page.overlay.activate("Send file…"));
    // The chooser comes on the next turn of the loop, titled with the device.
    env.wait("the chooser", || {
        env.page.overlay.kind() == OverlayKind::Dialog
            && find(&env.overlay(), "Send a file to Headphones").is_some()
    });
    let file = crate::testing::tmp_dir("dialog-bt-send-files").join("note.txt");
    std::fs::write(&file, "hello").unwrap();
    env.page
        .overlay
        .inputs()
        .remove(0)
        .text
        .set(file.display().to_string());
    assert!(env.page.overlay.activate("Choose"));
    let (_, obexd) = env.obexd.as_ref().unwrap();
    env.wait("the transfer", || obexd.count("SendFile") == 1);
    assert_eq!(obexd.calls()[0], "CreateSession AA:BB:CC:DD:EE:01 opp");
    assert_eq!(
        obexd.calls()[1],
        format!("SendFile {} {}", obex_fake::SESSION, file.display())
    );
    env.wait("the message", || {
        env.page.overlay.snackbar_text().as_deref() == Some("Sent “note.txt” to Headphones.")
    });
}

fn open_headphones(env: &BtEnv) -> Rc<PageView> {
    let view = PageView::new(&env.page, &page_of("bluetooth"));
    env.wait("the page", || view.available());
    env.wait("the devices", || {
        find_all(view.item(), "Device details").len() == 2
    });
    press(&find_all(view.item(), "Device details")[0]);
    env.wait("the dialog", || {
        env.page.overlay.kind() == OverlayKind::Dialog
            && find(&env.overlay(), "Hardware address").is_some()
    });
    view
}

#[test]
fn the_details_of_a_paired_device_are_a_dialog_with_its_facts() {
    let Some(env) = BtEnv::start("dialog-bt-details") else {
        return;
    };
    let _view = open_headphones(&env);
    // The rows: name, type, status, battery, address, trusted (the fixture's headphones are connected at 70 %).
    for (title, value) in [
        ("Name", "Headphones"),
        ("Type", "Headset"),
        ("Status", "Connected"),
        ("Battery", "70 %"),
        ("Hardware address", "AA:BB:CC:DD:EE:01"),
    ] {
        let row = find(&env.overlay(), title).unwrap_or_else(|| panic!("no row {title}"));
        assert_eq!(
            row.accessible().description.get_untracked(),
            value,
            "{title}"
        );
    }
    assert!(find(&env.overlay(), "Trusted").is_some());
    // Forgetting is in the dialog, not on the row.
    assert!(
        env.page
            .overlay
            .entries()
            .iter()
            .any(|(label, _)| label == "Forget")
    );
}

#[test]
fn the_trusted_switch_and_the_rename_button_write_the_devices_properties() {
    let Some(env) = BtEnv::start("dialog-bt-write") else {
        return;
    };
    let _view = open_headphones(&env);
    let row = find(&env.overlay(), "Trusted").unwrap();
    press(&find_role(&row, Role::Switch, None).unwrap());
    env.wait("the property", || {
        env.fake
            .count_calls(&format!("Set {} org.bluez.Device1 Trusted", bluez::DEV1))
            == 1
    });
    // Rename: a prompt on the next turn of the loop, starting with the current name.
    press(&find(&find(&env.overlay(), "Name").unwrap(), "Rename…").unwrap());
    env.wait("the prompt", || {
        env.page
            .overlay
            .entries()
            .iter()
            .any(|(label, _)| label == "Rename")
    });
    let inputs = env.page.overlay.inputs();
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].text.get_untracked(), "Headphones");
    inputs[0].text.set("Studio".to_owned());
    assert!(env.page.overlay.activate("Rename"));
    env.wait("the alias", || {
        env.fake
            .count_calls(&format!("Set {} org.bluez.Device1 Alias", bluez::DEV1))
            == 1
    });
}

#[test]
fn a_connected_headsets_details_hold_its_audio_profile_and_switch_it() {
    use crate::pages::connectivity::sound::cards::{CardTools, tests::DUMP};
    use crate::pages::connectivity::support::state_of;
    use crate::pages::connectivity::test_support::{DirectRunner, write_script};
    let Some(env) = BtEnv::start("dialog-bt-audio") else {
        return;
    };
    let bin = crate::testing::tmp_dir("dialog-bt-audio-tools").join("bin");
    // The card of the fixture's headphones (their address, in lower case as PipeWire may print it).
    write_script(
        &bin,
        "pw-dump",
        &format!(
            "cat <<'EOT'\n{}\nEOT",
            DUMP.replace("00:11:22:33:44:55", "aa:bb:cc:dd:ee:01")
        ),
    );
    write_script(&bin, "wpctl", r#"echo "wpctl $@" >> "$(dirname "$0")/log""#);
    let view = PageView::new(&env.page, &page_of("bluetooth"));
    env.wait("the page", || view.available());
    state_of::<bluetooth::BluetoothState>(&env.page).set_card_tools(
        DirectRunner::new(),
        CardTools {
            pw_dump: bin.join("pw-dump").display().to_string(),
            wpctl: bin.join("wpctl").display().to_string(),
            env: Vec::new(),
        },
    );
    env.wait("the devices", || {
        find_all(view.item(), "Device details").len() == 2
    });
    press(&find_all(view.item(), "Device details")[0]);
    env.wait("the audio row", || {
        env.page.overlay.kind() == OverlayKind::Dialog
            && find(&env.overlay(), "Audio profile").is_some()
    });
    assert_eq!(
        find(&env.overlay(), "Audio profile")
            .unwrap()
            .accessible()
            .description
            .get_untracked(),
        "Headset Head Unit (HSP/HFP)"
    );
    press(&find(&find(&env.overlay(), "Audio profile").unwrap(), "Change…").unwrap());
    env.wait("the form", || {
        env.page.overlay.kind() == OverlayKind::Dialog
            && find(&env.overlay(), "High Fidelity Playback (A2DP Sink)").is_some()
    });
    let click = |name: &str| {
        let item = find(&env.overlay(), name).unwrap_or_else(|| panic!("no {name}"));
        env.driver.click(&item);
    };
    click("High Fidelity Playback (A2DP Sink)");
    assert!(env.page.overlay.activate("Switch"));
    env.wait("the command", || {
        std::fs::read_to_string(bin.join("log"))
            .is_ok_and(|log| log.contains("wpctl set-profile 62 1"))
    });
    // The details come back.
    env.wait("the dialog again", || {
        env.page.overlay.kind() == OverlayKind::Dialog
            && find(&env.overlay(), "Hardware address").is_some()
    });
}

#[test]
fn forgetting_a_device_asks_first_and_then_removes_it() {
    let Some(env) = BtEnv::start("dialog-bt-forget") else {
        return;
    };
    let _view = open_headphones(&env);
    assert!(env.page.overlay.activate("Forget"));
    env.wait("the confirmation", || {
        env.page.overlay.kind() == OverlayKind::Dialog
            && find(&env.overlay(), "Forget device").is_some()
    });
    assert_eq!(env.fake.count_calls("RemoveDevice"), 0);
    assert!(env.page.overlay.activate("Forget"));
    env.wait("the removal", || env.fake.count_calls("RemoveDevice") == 1);
    assert!(
        env.fake
            .has_call(&format!("RemoveDevice {} {}", bluez::HCI0, bluez::DEV1))
    );
}

// ---- the lists fill their rows ----------------------------------------------------------------------------------

#[test]
fn a_list_of_rows_fills_its_row_without_an_empty_band_above_it() {
    let Some(env) = Env::start("dialog-band") else {
        return;
    };
    let view = PageView::new(&env.page, &page_of("network/wifi"));
    env.driver.window.content_item().add_child(view.item());
    view.item().width.set(1000.0);
    view.item().height.set(900.0);
    env.wait("the page", || view.available());
    // Six visible networks, and the saved one's row in Known networks has a details button too.
    env.wait("the networks", || {
        find_all(view.item(), "Network details").len() == 7
    });
    for id in ["network/wifi/networks", "network/wifi/known"] {
        let row = view.row(id).expect("the row");
        let control = row.control().cloned().expect("a control");
        let list = control
            .parts()
            .into_iter()
            .find(|(name, _)| *name == "list")
            .map(|(_, item)| item)
            .expect("the list");
        env.driver.frame();
        let (row, list) = (row.item().window_bounds(), list.window_bounds());
        // The old layout put the list under an empty title: 40 dp of nothing above the first row and the row's
        // padding on all sides.
        assert!(
            (list.y - row.y).abs() < 0.5,
            "{id}: the list starts at {} and its row at {}",
            list.y,
            row.y
        );
        assert!(
            (list.x - row.x).abs() < 0.5 && (list.width - row.width).abs() < 0.5,
            "{id}"
        );
        assert!(
            (list.height - row.height).abs() < 0.5,
            "{id}: {list:?} in {row:?}"
        );
    }
}
