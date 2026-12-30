// hyper-shell, no QML counterpart: tests of the 802.1X form and settings (docs/SETTINGS.md section 5.9, Wi-Fi). The
// expected keys and D-Bus types are those of nm-settings-dbus(5): `802-1x.eap` is `as`, `ca-cert` and `client-cert` and
// `private-key` are `ay` in NetworkManager's path scheme (`file://`, the path, NUL), `system-ca-certs` is `b`.
//
// Owner: settings-connectivity.

use super::*;

/// A file the form may name (certificates are only checked to exist).
fn file(name: &str) -> String {
    let path = crate::testing::tmp_dir("enterprise-files").join(name);
    std::fs::write(&path, "not a real certificate").expect("the file");
    path.display().to_string()
}

/// What the form's fields hold, field by field; what is not given is empty and the first choice.
#[derive(Default)]
struct Typed<'a> {
    method: usize,
    peap: usize,
    ttls: usize,
    identity: &'a str,
    anonymous: &'a str,
    password: &'a str,
    ca: &'a str,
    domain: &'a str,
    cert: &'a str,
    key: &'a str,
    key_password: &'a str,
}

impl Typed<'_> {
    /// The answers in the order of the form's fields.
    fn answers(&self) -> Vec<FormValue> {
        vec![
            FormValue::Choice(self.method),
            FormValue::Choice(self.peap),
            FormValue::Choice(self.ttls),
            FormValue::Text(self.identity.to_owned()),
            FormValue::Text(self.anonymous.to_owned()),
            FormValue::Secret(Secret::copy_from(self.password)),
            FormValue::Text(self.ca.to_owned()),
            FormValue::Text(self.domain.to_owned()),
            FormValue::Text(self.cert.to_owned()),
            FormValue::Text(self.key.to_owned()),
            FormValue::Secret(Secret::copy_from(self.key_password)),
        ]
    }
}

#[test]
fn the_form_asks_what_each_method_needs_and_nothing_else() {
    let form = enterprise_form("Corp");
    assert_eq!(form.title, "Connect to Corp");
    let labels: Vec<_> = form.fields.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(labels[0], "Authentication");
    assert!(labels.contains(&"Identity") && labels.contains(&"Password"));
    // Method 0 (PEAP) and 1 (TTLS) take a password and an outer identity, 2 (TLS) a certificate and a key.
    let shown = |label: &str| {
        form.fields
            .iter()
            .find(|f| f.label == label)
            .and_then(|f| f.shown_for.clone())
    };
    assert_eq!(shown("Password"), Some((0, vec![0, 1])));
    assert_eq!(shown("User certificate"), Some((0, vec![2])));
    assert_eq!(shown("Private key"), Some((0, vec![2])));
    assert_eq!(shown("Private key password"), Some((0, vec![2])));
    assert_eq!(shown("Identity"), None);
    assert_eq!(shown("CA certificate"), None);
}

#[test]
fn peap_with_mschapv2_makes_the_settings_of_a_username_and_password_network() {
    let request = enterprise_request(
        b"Corp".to_vec(),
        false,
        Typed {
            identity: "alice@corp.example",
            anonymous: "anonymous@corp.example",
            password: "s3cret",
            domain: "radius.corp.example",
            ..Typed::default()
        }
        .answers(),
    )
    .expect("a complete request");
    let settings = enterprise_settings(&request, false);
    assert_eq!(settings.id().as_deref(), Some("Corp"));
    assert_eq!(
        settings.connection_type().as_deref(),
        Some("802-11-wireless")
    );
    assert_eq!(settings.ssid().as_deref(), Some(&b"Corp"[..]));
    assert_eq!(settings.wifi_mode().as_deref(), Some("infrastructure"));
    assert_eq!(settings.get_bool("802-11-wireless", "hidden"), None);
    assert_eq!(settings.key_mgmt().as_deref(), Some("wpa-eap"));
    assert_eq!(settings.get_strings("802-1x", "eap").unwrap(), ["peap"]);
    assert_eq!(
        settings.get_str("802-1x", "identity").as_deref(),
        Some("alice@corp.example")
    );
    assert_eq!(
        settings.get_str("802-1x", "anonymous-identity").as_deref(),
        Some("anonymous@corp.example")
    );
    assert_eq!(
        settings.get_str("802-1x", "phase2-auth").as_deref(),
        Some("mschapv2")
    );
    assert_eq!(
        settings.get_secret("802-1x", "password").unwrap().expose(),
        "s3cret"
    );
    // Without a CA file the system's certificates check the server.
    assert_eq!(settings.get_bool("802-1x", "system-ca-certs"), Some(true));
    assert!(settings.get("802-1x", "ca-cert").is_none());
    assert_eq!(
        settings.get_str("802-1x", "domain-suffix-match").as_deref(),
        Some("radius.corp.example")
    );
    assert!(settings.get("802-1x", "client-cert").is_none());
    assert!(!format!("{settings:?}").contains("s3cret"));
}

#[test]
fn ttls_takes_its_own_inner_method_and_a_ca_file_in_networkmanagers_path_scheme() {
    let ca = file("ca.pem");
    let request = enterprise_request(
        b"Campus".to_vec(),
        false,
        // TTLS, inner method 0 of TTLS (PAP); the PEAP field's choice 2 (MD5) is hidden and ignored.
        Typed {
            method: 1,
            peap: 2,
            identity: "bob",
            password: "pw",
            ca: &ca,
            ..Typed::default()
        }
        .answers(),
    )
    .unwrap();
    let settings = enterprise_settings(&request, true);
    assert_eq!(settings.get_strings("802-1x", "eap").unwrap(), ["ttls"]);
    assert_eq!(
        settings.get_str("802-1x", "phase2-auth").as_deref(),
        Some("pap")
    );
    assert_eq!(settings.get_bool("802-11-wireless", "hidden"), Some(true));
    assert!(settings.get("802-1x", "anonymous-identity").is_none());
    assert!(settings.get("802-1x", "system-ca-certs").is_none());
    let mut expected = format!("file://{ca}").into_bytes();
    expected.push(0);
    assert_eq!(settings.get_bytes("802-1x", "ca-cert"), Some(expected));
}

#[test]
fn tls_takes_the_users_certificate_and_key_and_no_password_or_inner_method() {
    let (cert, key) = (file("user.pem"), file("user.key"));
    let request = enterprise_request(
        b"Lab".to_vec(),
        false,
        Typed {
            method: 2,
            identity: "carol",
            password: "ignored",
            cert: &cert,
            key: &key,
            key_password: "keypw",
            ..Typed::default()
        }
        .answers(),
    )
    .unwrap();
    let settings = enterprise_settings(&request, false);
    assert_eq!(settings.get_strings("802-1x", "eap").unwrap(), ["tls"]);
    assert!(settings.get("802-1x", "phase2-auth").is_none());
    assert!(settings.get("802-1x", "password").is_none());
    assert_eq!(
        settings
            .get_secret("802-1x", "private-key-password")
            .unwrap()
            .expose(),
        "keypw"
    );
    let mut expected = format!("file://{cert}").into_bytes();
    expected.push(0);
    assert_eq!(settings.get_bytes("802-1x", "client-cert"), Some(expected));
    let mut expected = format!("file://{key}").into_bytes();
    expected.push(0);
    assert_eq!(settings.get_bytes("802-1x", "private-key"), Some(expected));
}

#[test]
fn wpa3_enterprise_192_bit_networks_get_their_key_management() {
    let request = enterprise_request(
        b"Gov".to_vec(),
        true,
        Typed {
            identity: "dave",
            password: "pw",
            ..Typed::default()
        }
        .answers(),
    )
    .unwrap();
    assert_eq!(
        enterprise_settings(&request, false).key_mgmt().as_deref(),
        Some("wpa-eap-suite-b-192")
    );
}

#[test]
fn an_incomplete_or_wrong_form_says_what_to_fix() {
    let error = |answers: Vec<FormValue>| {
        enterprise_request(b"X".to_vec(), false, answers)
            .err()
            .expect("an error")
    };
    assert_eq!(
        error(
            Typed {
                password: "pw",
                ..Typed::default()
            }
            .answers()
        ),
        "Enter your identity."
    );
    assert_eq!(
        error(
            Typed {
                identity: "alice",
                ..Typed::default()
            }
            .answers()
        ),
        "Enter your password."
    );
    assert_eq!(
        error(
            Typed {
                method: 2,
                identity: "alice",
                ..Typed::default()
            }
            .answers()
        ),
        "Choose your certificate and private key files."
    );
    assert!(
        error(
            Typed {
                identity: "alice",
                password: "pw",
                ca: "relative/ca.pem",
                ..Typed::default()
            }
            .answers()
        )
        .contains("full path")
    );
    assert!(
        error(
            Typed {
                identity: "alice",
                password: "pw",
                ca: "/nonexistent/ca.pem",
                ..Typed::default()
            }
            .answers()
        )
        .contains("no file")
    );
}

#[test]
fn certificate_paths_are_nul_terminated_uris() {
    let value = path_scheme("/etc/ssl/ca.pem");
    let bytes = Vec::<u8>::try_from(value).unwrap();
    assert_eq!(bytes, b"file:///etc/ssl/ca.pem\0");
}

// ---- a cable's 802.1X ---------------------------------------------------------------------------------------------

#[test]
fn a_cables_form_is_the_wifi_form_worded_for_a_cable() {
    let wired = wired_form("Office");
    let wifi = enterprise_form("Office");
    assert_eq!(wired.title, "802.1X security of Office");
    assert_eq!(wired.accept, "Save");
    assert!(wired.text.contains("cable"));
    assert_eq!(wired.fields, wifi.fields, "the same questions");
}

#[test]
fn the_802_1x_setting_of_a_wired_profile_replaces_the_old_one_and_leaves_the_rest() {
    let mut profile = ConnectionSettings::default();
    profile.set("connection", "id", text("Office"));
    profile.set("802-3-ethernet", "mtu", text("kept"));
    // An earlier TLS setup with its certificate: it must not survive a switch to PEAP.
    profile.set("802-1x", "eap", strings(&["tls"]));
    profile.set("802-1x", "client-cert", path_scheme("/old/cert.pem"));
    let request = enterprise_request(
        Vec::new(),
        false,
        Typed {
            identity: "alice",
            password: "pw",
            ..Typed::default()
        }
        .answers(),
    )
    .expect("a complete request");
    set_dot1x(&mut profile, &request);
    assert_eq!(
        profile.get_strings("802-1x", "eap"),
        Some(vec!["peap".to_owned()])
    );
    assert_eq!(
        profile.get_str("802-1x", "identity").as_deref(),
        Some("alice")
    );
    assert_eq!(
        profile.get_str("802-1x", "phase2-auth").as_deref(),
        Some("mschapv2")
    );
    assert!(profile.get("802-1x", "client-cert").is_none());
    assert_eq!(profile.id().as_deref(), Some("Office"));
    assert_eq!(
        profile.get_str("802-3-ethernet", "mtu").as_deref(),
        Some("kept")
    );
    assert!(
        profile
            .get("802-11-wireless-security", "key-mgmt")
            .is_none(),
        "a cable has no Wi-Fi security"
    );
    assert_eq!(
        dot1x_summary(&profile),
        Some(("peap".to_owned(), "alice".to_owned()))
    );
}

#[test]
fn turning_802_1x_off_removes_the_whole_setting() {
    let mut profile = ConnectionSettings::default();
    profile.set("connection", "id", text("Office"));
    profile.set("802-1x", "eap", strings(&["peap"]));
    profile.set("802-1x", "identity", text("alice"));
    remove_dot1x(&mut profile);
    assert!(!profile.map.contains_key("802-1x"));
    assert_eq!(dot1x_summary(&profile), None);
    assert_eq!(profile.id().as_deref(), Some("Office"));
}
