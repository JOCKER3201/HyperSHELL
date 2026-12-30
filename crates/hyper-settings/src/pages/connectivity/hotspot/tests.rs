// hyper-shell, no QML counterpart: tests of the Hotspot page's structure (docs/SETTINGS.md section 5.9); what the rows
// write is tested with the shared state against a fake NetworkManager (`network/tests.rs`).
//
// Owner: settings-connectivity.

use super::*;
use crate::controls::ControlKind;
use crate::page::ControlSpec;

#[test]
fn the_page_has_the_rows_of_the_contract() {
    let page = page();
    assert_eq!(
        (page.id, page.category, page.title),
        ("network/hotspot", "network", "Hotspot")
    );
    let ids: Vec<_> = page.rows().map(|row| row.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "network/hotspot/enabled",
            "network/hotspot/name",
            "network/hotspot/password",
            "network/hotspot/open",
            "network/hotspot/band",
            "network/hotspot/channel",
            "network/hotspot/code"
        ]
    );
    assert!(
        page.available.is_some(),
        "no access point capable adapter: the page says so"
    );
}

#[test]
fn the_password_is_a_password_field_and_a_secret() {
    let page = page();
    let password = page.row("network/hotspot/password").unwrap();
    assert!(password.secret);
    assert!(matches!(
        password.control,
        ControlSpec::Kind(ControlKind::Password { .. })
    ));
    assert!(!page.row("network/hotspot/name").unwrap().secret);
}

#[test]
fn the_band_offers_automatic_and_the_two_ranges() {
    let page = page();
    let ControlSpec::Kind(ControlKind::ButtonGroup { options }) =
        &page.row("network/hotspot/band").unwrap().control
    else {
        panic!("the band is a button group");
    };
    let values: Vec<_> = options
        .iter()
        .map(|option| {
            (
                option.value.as_str().unwrap().to_owned(),
                option.label.clone(),
            )
        })
        .collect();
    assert_eq!(
        values,
        [
            (String::new(), "Automatic".to_owned()),
            ("bg".to_owned(), "2.4 GHz".to_owned()),
            ("a".to_owned(), "5 GHz".to_owned())
        ]
    );
}

#[test]
fn the_password_row_hands_its_text_over_as_a_secret_and_saves_it_with_the_hotspot() {
    use std::time::Duration;

    use hypertk::dconf::Variant;
    use hypertk_dbus::testing::PrivateBus;

    use crate::frame::page_view::PageView;
    use crate::pages::connectivity::fake_nm::FakeNm;
    use crate::pages::connectivity::test_support::{bus_tag, event_loop, page_on, run_until};

    let (_window, base) = crate::testing::context(1000.0, 900.0);
    let Some(bus) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let fake = FakeNm::start(&bus);
    let page = page_on(Some(&bus), None, &base, "hotspot-password");
    let view = PageView::new(&page, &super::page());
    let event_loop = event_loop();
    run_until(&event_loop, Duration::from_secs(20), "the page", || {
        view.available()
    });
    let password = view.row("network/hotspot/password").expect("the row");
    // Too short: refused before NetworkManager hears of it.
    assert!(
        password
            .value()
            .unwrap()
            .set(Variant::String("short".to_owned()))
            .is_err()
    );
    assert_eq!(fake.count("Update"), 0);
    password
        .value()
        .unwrap()
        .set(Variant::String("a-better-password".to_owned()))
        .expect("writable");
    run_until(&event_loop, Duration::from_secs(20), "the profile", || {
        fake.count("Update") == 1
    });
    let (settings,): (crate::pages::connectivity::fake_nm::SettingsMap,) =
        fake.calls_of("Update")[0].args();
    assert_eq!(
        String::try_from(
            settings["802-11-wireless-security"]["psk"]
                .try_clone()
                .unwrap()
        )
        .unwrap(),
        "a-better-password"
    );
    // The row never shows it: not in the value, not in the report.
    assert_eq!(
        password.value().unwrap().get(),
        Variant::String(String::new())
    );
    assert!(!password.report().to_string().contains("a-better-password"));
}

// ---- the rows operated through the page --------------------------------------------------------------------------

use std::rc::Rc;
use std::time::Duration;

use hypertk::a11y::Role;
use hypertk_dbus::testing::PrivateBus;

use crate::frame::page_view::PageView;
use crate::pages::connectivity::fake_nm::{self as nm, FakeNm};
use crate::pages::connectivity::test_support::{
    Driver, bus_tag, event_loop, find, find_role, page_on, press, run_until,
};

/// The Hotspot page over the fake NetworkManager (its fixture has the profile `Hotspot_1234` with a password and an
/// adapter that can be an access point), in a window.
struct Env {
    event_loop: hypertk::core::EventLoop,
    driver: Driver,
    page: Rc<crate::page::PageContext>,
    view: Rc<PageView>,
    fake: FakeNm,
    _bus: PrivateBus,
}

impl Env {
    fn start(name: &str) -> Option<Env> {
        let (window, base) = crate::testing::context(1000.0, 1200.0);
        let Some(bus) = PrivateBus::start(&bus_tag()) else {
            println!("skipped: dbus-daemon not found");
            return None;
        };
        let fake = FakeNm::start(&bus);
        let page = page_on(Some(&bus), None, &base, name);
        let view = PageView::new(&page, &super::page());
        window.content_item().add_child(view.item());
        view.item().width.set(1000.0);
        view.item().height.set(1200.0);
        let env = Env {
            event_loop: event_loop(),
            driver: Driver::new(window),
            page,
            view,
            fake,
            _bus: bus,
        };
        env.wait("the page", || env.view.available());
        env.wait("the profile", || {
            env.view
                .row("network/hotspot/band")
                .is_some_and(|row| row.enabled())
        });
        Some(env)
    }

    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        run_until(&self.event_loop, Duration::from_secs(20), what, done);
        self.driver.frame();
    }

    /// NetworkManager tells the pages that the profile changed (the fake stores an update without announcing it).
    fn announce_update(&self) {
        let settings = self
            .fake
            .profile_settings(&nm::profile(5))
            .expect("the profile");
        self.fake.update_profile(&nm::profile(5), settings);
    }

    fn last_update(&self) -> nm::SettingsMap {
        let (settings,): (nm::SettingsMap,) = self
            .fake
            .calls_of("Update")
            .last()
            .expect("an Update call")
            .args();
        settings
    }
}

#[test]
fn typing_the_network_name_and_picking_the_band_write_the_profile() {
    let Some(env) = Env::start("hotspot-controls") else {
        return;
    };
    // The name: click the field, type, Return (the field finishes editing).
    env.driver.frame();
    let field = find(env.view.item(), "Network name").expect("the name field");
    env.driver.click(&field);
    // The field holds the current name: select all and replace it.
    env.driver.key(hypertk::input::Keysym(0x61), 0x4);
    env.driver.type_text("Cafe Wifi");
    env.driver.key(hypertk::input::Keysym::RETURN, 0);
    env.wait("the rename", || env.fake.count("Update") == 1);
    let settings = env.last_update();
    let ssid: Vec<u8> = settings["802-11-wireless"]["ssid"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(ssid, b"Cafe Wifi");
    // The password NetworkManager kept goes along: the rename does not lose it.
    assert_eq!(
        String::try_from(
            settings["802-11-wireless-security"]["psk"]
                .try_clone()
                .unwrap()
        )
        .unwrap(),
        "secretpass"
    );
    env.announce_update();
    // The band: the segment "5 GHz".
    let segment = find(env.view.item(), "5 GHz").expect("the band's segment");
    env.driver.click(&segment);
    env.wait("the band", || env.fake.count("Update") == 2);
    let settings = env.last_update();
    assert_eq!(
        settings["802-11-wireless"]["band"]
            .downcast_ref::<&str>()
            .ok(),
        Some("a")
    );
    env.announce_update();
    env.wait("the band in the view", || {
        find_role(env.view.item(), Role::Tab, Some("5 GHz")).is_some_and(|tab| {
            tab.accessible()
                .states
                .get_untracked()
                .contains(hypertk::a11y::States::SELECTED)
        })
    });
}

#[test]
fn the_channel_row_follows_the_band_and_says_why_a_channel_is_refused() {
    let Some(env) = Env::start("hotspot-channel-row") else {
        return;
    };
    // Without a band the row says what to do first.
    let report = env.view.row("network/hotspot/channel").unwrap().report();
    assert_eq!(
        report["reason"],
        "Choose a band first: a channel belongs to a band"
    );
    env.driver
        .click(&find(env.view.item(), "5 GHz").expect("the band's segment"));
    env.wait("the band", || env.fake.count("Update") == 1);
    env.announce_update();
    env.wait("the row", || {
        env.view
            .row("network/hotspot/channel")
            .is_some_and(|row| row.enabled())
    });
    // A 2.4 GHz channel on 5 GHz: refused with the sentence in the snackbar, nothing written.
    let spin = find_role(env.view.item(), Role::SpinButton, Some("Channel")).expect("the stepper");
    let input = spin
        .children()
        .into_iter()
        .find_map(|child| find(&child, "Channel"))
        .unwrap_or(spin.clone());
    env.driver.click(&input);
    env.driver.key(hypertk::input::Keysym(0x61), 0x4);
    env.driver.type_text("6");
    env.driver.key(hypertk::input::Keysym::RETURN, 0);
    env.wait("the message", || {
        env.page.overlay.snackbar_text().as_deref() == Some("Channel 6 is not on the 5 GHz band.")
    });
    assert_eq!(env.fake.count("Update"), 1);
    // A 5 GHz channel is written as `channel`.
    env.driver.click(&input);
    env.driver.key(hypertk::input::Keysym(0x61), 0x4);
    env.driver.type_text("44");
    env.driver.key(hypertk::input::Keysym::RETURN, 0);
    env.wait("the channel", || env.fake.count("Update") == 2);
    assert_eq!(
        u32::try_from(
            env.last_update()["802-11-wireless"]["channel"]
                .try_clone()
                .unwrap()
        )
        .unwrap(),
        44
    );
}

#[test]
fn the_open_switch_removes_the_security_and_the_password_row_says_why_it_is_off() {
    let Some(env) = Env::start("hotspot-open-row") else {
        return;
    };
    let row = env.view.row("network/hotspot/open").expect("the row");
    press(&find_role(row.item(), Role::Switch, None).expect("its switch"));
    env.wait("the update", || env.fake.count("Update") == 1);
    assert!(!env.last_update().contains_key("802-11-wireless-security"));
    env.announce_update();
    env.wait("the password row off", || {
        !env.view.row("network/hotspot/password").unwrap().enabled()
    });
    let report = env.view.row("network/hotspot/password").unwrap().report();
    assert!(
        report["reason"]
            .as_str()
            .unwrap()
            .contains("This hotspot is open"),
        "{report}"
    );
}

#[test]
fn the_qr_button_shows_a_code_that_decodes_to_the_hotspots_modules() {
    let Some(env) = Env::start("hotspot-code") else {
        return;
    };
    let button = find(
        env.view.row("network/hotspot/code").unwrap().item(),
        "Show QR code…",
    )
    .expect("the row's button");
    press(&button);
    env.wait("the dialog", || {
        env.page.overlay.kind() == crate::frame::overlay::OverlayKind::Dialog
            && find(env.page.overlay.item(), "QR code to join the network").is_some()
    });
    assert!(
        find(env.page.overlay.item(), "Hotspot_1234").is_some(),
        "the dialog is titled with the network"
    );
    // What the dialog draws is the symbol of the Wi-Fi payload; an SVG decoder reads our file back.
    let payload = "WIFI:T:WPA;S:Hotspot_1234;P:secretpass;;";
    let code = crate::pages::connectivity::qr::Qr::encode(payload).unwrap();
    let side = code.size() + 8;
    let pixels = hypertk::image::decode(
        code.to_svg().as_bytes(),
        Some((side as u32 * 4, side as u32 * 4)),
        1,
    )
    .expect("the SVG decodes");
    for y in 0..code.size() {
        for x in 0..code.size() {
            let at = pixels.pixel(((x + 4) * 4 + 2) as u32, ((y + 4) * 4 + 2) as u32);
            let dark = at[0] < 128;
            assert_eq!(dark, code.is_dark(x, y), "module {x},{y}: {at:?}");
        }
    }
    // The quiet zone is white.
    assert_eq!(pixels.pixel(1, 1)[0], 255);
}
