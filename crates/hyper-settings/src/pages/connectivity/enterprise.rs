// hyper-shell, no QML counterpart: the form and the NetworkManager settings of a WPA/WPA2/WPA3-Enterprise (802.1X)
// Wi-Fi network (GNOME Settings' Wi-Fi panel and DMS's NetworkWifiTab offer "Enterprise" security): the EAP method
// (PEAP, TTLS or TLS), the inner authentication, the identity, the password, the certificates. The settings are those of
// nm-settings-dbus(5): `802-11-wireless-security` (`key-mgmt` `wpa-eap`, or `wpa-eap-suite-b-192`) and `802-1x`
// (`eap`, `identity`, `anonymous-identity`, `password`, `phase2-auth`, `ca-cert`, `system-ca-certs`,
// `domain-suffix-match`, `client-cert`, `private-key`, `private-key-password`). Certificate files are given as
// NetworkManager's path scheme: `file://` and the absolute path, NUL-terminated (`ay`). Passwords are `Secret`s from the
// form's field to the settings, whose copies are wiped with them.
//
// Owner: settings-connectivity.

use std::path::Path;

use hypertk_dbus::Secret;
use hypertk_dbus::zvariant::{OwnedValue, Value};
use hypertk_svc_network::ConnectionSettings;

use super::form::{FormField, FormSpec, FormValue};

/// The EAP methods the form offers, in the form's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eap {
    /// Protected EAP: a server certificate, then the user's name and password inside the tunnel.
    Peap,
    /// Tunnelled TLS: the same with a non-EAP inner method (PAP, CHAP, ...).
    Ttls,
    /// TLS: the user's certificate and private key.
    Tls,
}

impl Eap {
    /// The method's `802-1x.eap` name.
    pub fn name(self) -> &'static str {
        match self {
            Eap::Peap => "peap",
            Eap::Ttls => "ttls",
            Eap::Tls => "tls",
        }
    }
}

/// The inner methods of PEAP: label and `phase2-auth`.
pub const PEAP_INNER: [(&str, &str); 3] =
    [("MSCHAPv2", "mschapv2"), ("GTC", "gtc"), ("MD5", "md5")];

/// The inner methods of TTLS: label and `phase2-auth`.
pub const TTLS_INNER: [(&str, &str); 5] = [
    ("PAP", "pap"),
    ("MSCHAPv2", "mschapv2"),
    ("CHAP", "chap"),
    ("MSCHAP", "mschap"),
    ("GTC", "gtc"),
];

/// The EAP choices in the form's order.
pub const METHODS: [(&str, Eap); 3] = [
    ("Protected EAP (PEAP)", Eap::Peap),
    ("Tunneled TLS (TTLS)", Eap::Ttls),
    ("TLS", Eap::Tls),
];

/// What the form asks for.
pub struct EnterpriseRequest {
    /// The network's name (its SSID).
    pub ssid: Vec<u8>,
    /// The network announces Suite-B 192-bit security (WPA3 Enterprise).
    pub suite_b: bool,
    /// The EAP method.
    pub eap: Eap,
    /// The `phase2-auth` of PEAP and TTLS (`""` for TLS).
    pub inner: &'static str,
    /// The user's identity.
    pub identity: String,
    /// The outer identity sent in the clear (`""`: the identity).
    pub anonymous: String,
    /// The password of PEAP and TTLS.
    pub password: Option<Secret>,
    /// The server certificate's file (`""`: the system's certificates check the server).
    pub ca_cert: String,
    /// The server's domain (`domain-suffix-match`, `""`: not checked).
    pub domain: String,
    /// The user's certificate file (TLS).
    pub client_cert: String,
    /// The user's private key file (TLS).
    pub private_key: String,
    /// The private key's password (TLS; `None`: the key has none).
    pub key_password: Option<Secret>,
}

/// The form's fields, in the order [`enterprise_request`] reads them.
pub fn enterprise_form(name: &str) -> FormSpec {
    let methods: Vec<&str> = METHODS.iter().map(|(label, _)| *label).collect();
    let peap: Vec<&str> = PEAP_INNER.iter().map(|(label, _)| *label).collect();
    let ttls: Vec<&str> = TTLS_INNER.iter().map(|(label, _)| *label).collect();
    FormSpec {
        title: format!("Connect to {name}"),
        text: "This network needs 802.1X authentication.".to_owned(),
        fields: vec![
            FormField::choice("Authentication", &methods, 0),
            FormField::choice("Inner authentication", &peap, 0).shown_for(0, &[0]),
            FormField::choice("Inner authentication", &ttls, 0).shown_for(0, &[1]),
            FormField::text("Identity", "", ""),
            FormField::text("Anonymous identity", "", "Optional").shown_for(0, &[0, 1]),
            FormField::secret("Password").shown_for(0, &[0, 1]),
            FormField::text(
                "CA certificate",
                "",
                "Optional: a .pem or .crt file; empty checks against the system's certificates",
            ),
            FormField::text("Domain", "", "Optional: the server's domain"),
            FormField::text("User certificate", "", "A .pem or .crt file").shown_for(0, &[2]),
            FormField::text("Private key", "", "A .pem or .key file").shown_for(0, &[2]),
            FormField::secret("Private key password").shown_for(0, &[2]),
        ],
        accept: "Connect".to_owned(),
    }
}

/// The form's answers as a request, or the sentence that says what is missing or wrong. `suite_b`: the network's
/// announced security is WPA3 Enterprise 192-bit.
pub fn enterprise_request(
    ssid: Vec<u8>,
    suite_b: bool,
    answers: Vec<FormValue>,
) -> Result<EnterpriseRequest, String> {
    let mut answers = answers.into_iter();
    let mut next = || answers.next().unwrap_or(FormValue::Text(String::new()));
    let method = next().choice();
    let peap = next().choice();
    let ttls = next().choice();
    let text = |value: FormValue| value.text().trim().to_owned();
    let identity = text(next());
    let anonymous = text(next());
    let password = next().into_secret();
    let ca_cert = text(next());
    let domain = text(next());
    let client_cert = text(next());
    let private_key = text(next());
    let key_password = next().into_secret();
    let (_, eap) = METHODS.get(method).copied().unwrap_or(METHODS[0]);
    let inner = match eap {
        Eap::Peap => PEAP_INNER.get(peap).copied().unwrap_or(PEAP_INNER[0]).1,
        Eap::Ttls => TTLS_INNER.get(ttls).copied().unwrap_or(TTLS_INNER[0]).1,
        Eap::Tls => "",
    };
    if identity.is_empty() {
        return Err("Enter your identity.".to_owned());
    }
    match eap {
        Eap::Peap | Eap::Ttls if password.is_none() => {
            return Err("Enter your password.".to_owned());
        }
        Eap::Tls if client_cert.is_empty() || private_key.is_empty() => {
            return Err("Choose your certificate and private key files.".to_owned());
        }
        _ => {}
    }
    for (what, path) in [
        ("CA certificate", &ca_cert),
        ("User certificate", &client_cert),
        ("Private key", &private_key),
    ] {
        if !path.is_empty() {
            check_file(what, path)?;
        }
    }
    Ok(EnterpriseRequest {
        ssid,
        suite_b,
        eap,
        inner,
        identity,
        anonymous,
        password: if eap == Eap::Tls { None } else { password },
        ca_cert,
        domain,
        client_cert: if eap == Eap::Tls {
            client_cert
        } else {
            String::new()
        },
        private_key: if eap == Eap::Tls {
            private_key
        } else {
            String::new()
        },
        key_password: if eap == Eap::Tls { key_password } else { None },
    })
}

fn check_file(what: &str, path: &str) -> Result<(), String> {
    let file = Path::new(path);
    if !file.is_absolute() {
        return Err(format!("{what}: enter the file's full path."));
    }
    if !file.is_file() {
        return Err(format!("{what}: there is no file at that path."));
    }
    Ok(())
}

fn text(value: &str) -> OwnedValue {
    OwnedValue::try_from(Value::from(value.to_owned())).expect("a string is a plain value")
}

fn strings(values: &[&str]) -> OwnedValue {
    OwnedValue::try_from(Value::from(
        values
            .iter()
            .map(|s| (*s).to_owned())
            .collect::<Vec<String>>(),
    ))
    .expect("an array of strings is a plain value")
}

/// A certificate or key file as NetworkManager's `ay` path scheme: `file://<path>` and a NUL.
pub fn path_scheme(path: &str) -> OwnedValue {
    let mut bytes = b"file://".to_vec();
    bytes.extend_from_slice(path.as_bytes());
    bytes.push(0);
    OwnedValue::try_from(Value::from(bytes)).expect("a byte array is a plain value")
}

/// The settings of the profile for `request`: a station profile with 802.1X. `hidden`: the network does not announce
/// its name.
pub fn enterprise_settings(request: &EnterpriseRequest, hidden: bool) -> ConnectionSettings {
    let mut settings = ConnectionSettings::default();
    settings.set(
        "connection",
        "id",
        text(&String::from_utf8_lossy(&request.ssid)),
    );
    settings.set("connection", "type", text("802-11-wireless"));
    settings.set(
        "802-11-wireless",
        "ssid",
        OwnedValue::try_from(Value::from(request.ssid.clone())).expect("bytes"),
    );
    settings.set("802-11-wireless", "mode", text("infrastructure"));
    if hidden {
        settings.set(
            "802-11-wireless",
            "hidden",
            OwnedValue::try_from(Value::from(true)).expect("a boolean"),
        );
    }
    settings.set(
        "802-11-wireless-security",
        "key-mgmt",
        text(if request.suite_b {
            "wpa-eap-suite-b-192"
        } else {
            "wpa-eap"
        }),
    );
    set_dot1x(&mut settings, request);
    settings
}

/// Writes the request's `802-1x` setting into a profile, replacing any 802.1X setting it had (Wi-Fi's station profile
/// and a wired profile share it).
pub fn set_dot1x(settings: &mut ConnectionSettings, request: &EnterpriseRequest) {
    settings.map.remove("802-1x");
    settings.set("802-1x", "eap", strings(&[request.eap.name()]));
    settings.set("802-1x", "identity", text(&request.identity));
    if !request.anonymous.is_empty() {
        settings.set("802-1x", "anonymous-identity", text(&request.anonymous));
    }
    if !request.inner.is_empty() {
        settings.set("802-1x", "phase2-auth", text(request.inner));
    }
    if let Some(password) = &request.password {
        settings.set_secret("802-1x", "password", password);
    }
    if request.ca_cert.is_empty() {
        // The server is checked against the system's certificates.
        settings.set(
            "802-1x",
            "system-ca-certs",
            OwnedValue::try_from(Value::from(true)).expect("a boolean"),
        );
    } else {
        settings.set("802-1x", "ca-cert", path_scheme(&request.ca_cert));
    }
    if !request.domain.is_empty() {
        settings.set("802-1x", "domain-suffix-match", text(&request.domain));
    }
    if request.eap == Eap::Tls {
        settings.set("802-1x", "client-cert", path_scheme(&request.client_cert));
        settings.set("802-1x", "private-key", path_scheme(&request.private_key));
        if let Some(password) = &request.key_password {
            settings.set_secret("802-1x", "private-key-password", password);
        }
    }
}

/// Takes the 802.1X setting out of a profile (the wired profile then needs no authentication).
pub fn remove_dot1x(settings: &mut ConnectionSettings) {
    settings.map.remove("802-1x");
}

/// What a profile's 802.1X setting says: the EAP method's name and the identity, or `None` without 802.1X.
pub fn dot1x_summary(settings: &ConnectionSettings) -> Option<(String, String)> {
    let eap = settings.get_strings("802-1x", "eap")?.into_iter().next()?;
    Some((
        eap,
        settings.get_str("802-1x", "identity").unwrap_or_default(),
    ))
}

/// The form of a wired profile's 802.1X security: the Wi-Fi form's fields, worded for a cable.
pub fn wired_form(name: &str) -> FormSpec {
    let mut form = enterprise_form(name);
    form.title = format!("802.1X security of {name}");
    form.text =
        "The network this cable joins asks every device to authenticate with 802.1X.".to_owned();
    form.accept = "Save".to_owned();
    form
}

#[cfg(test)]
mod tests;
