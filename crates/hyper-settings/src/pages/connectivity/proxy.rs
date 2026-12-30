// hyper-shell, no QML counterpart: the Proxy page (docs/SETTINGS.md section 5.9), GNOME's proxy keys
// (`org.gnome.system.proxy` and its children), which glib-networking's resolver reads for every GIO application.
//
// Owner: settings-connectivity.

use crate::controls::{ControlKind, Unit};
use crate::data::KeyRef;
use crate::page::{Condition, PageSpec, RowSpec, SectionSpec};

const MODE: &str = "/system/proxy/mode";
const URL: &str = "/system/proxy/autoconfig-url";
const IGNORE: &str = "/system/proxy/ignore-hosts";
const SAME: &str = "/system/proxy/use-same-proxy";
const HTTP_AUTH: &str = "/system/proxy/http/use-authentication";

fn manual() -> Condition {
    Condition::Equals(KeyRef::new(MODE), "manual")
}

fn manual_separate() -> Condition {
    Condition::All(vec![manual(), Condition::False(KeyRef::new(SAME))])
}

fn port(path: &'static str, title: &'static str) -> RowSpec {
    RowSpec::key(path, title).control(ControlKind::stepper(0.0, 65535.0, 1.0, Unit::None))
}

/// The Proxy page.
pub fn page() -> PageSpec {
    PageSpec::new("network/proxy", "network", "Proxy", "vpn_lock")
        .hint("Automatic or manual proxy servers")
        .keywords(&[
            "proxy",
            "socks",
            "pac",
            "http proxy",
            "https proxy",
            "ftp proxy",
            "ignore hosts",
        ])
        .section(SectionSpec::untitled(vec![
            RowSpec::key(MODE, "Proxy")
                .icon("vpn_lock")
                .summary("Used by applications that follow GNOME's network settings")
                .control(ControlKind::button_group(&[
                    ("none", "Off"),
                    ("auto", "Automatic"),
                    ("manual", "Manual"),
                ])),
            RowSpec::key(URL, "Configuration URL")
                .icon("link")
                .visible_when(Condition::Equals(KeyRef::new(MODE), "auto")),
        ]))
        .section(
            SectionSpec::new(
                "Servers",
                vec![
                    RowSpec::key("/system/proxy/http/host", "HTTP proxy"),
                    port("/system/proxy/http/port", "HTTP port"),
                    RowSpec::key(SAME, "Use the HTTP proxy for everything")
                        .summary("The other protocols use the HTTP proxy too"),
                    RowSpec::key("/system/proxy/https/host", "HTTPS proxy")
                        .visible_when(manual_separate()),
                    port("/system/proxy/https/port", "HTTPS port").visible_when(manual_separate()),
                    RowSpec::key("/system/proxy/ftp/host", "FTP proxy")
                        .visible_when(manual_separate()),
                    port("/system/proxy/ftp/port", "FTP port").visible_when(manual_separate()),
                    RowSpec::key("/system/proxy/socks/host", "SOCKS host")
                        .visible_when(manual_separate()),
                    port("/system/proxy/socks/port", "SOCKS port").visible_when(manual_separate()),
                ],
            )
            .visible_when(manual()),
        )
        .section(
            SectionSpec::new(
                "Authentication",
                vec![
                    RowSpec::key(HTTP_AUTH, "HTTP authentication")
                        .summary("Sign in to the HTTP proxy with a user name and password"),
                    RowSpec::key("/system/proxy/http/authentication-user", "User name")
                        .visible_when(Condition::True(KeyRef::new(HTTP_AUTH))),
                    RowSpec::key("/system/proxy/http/authentication-password", "Password")
                        .control(ControlKind::Password {
                            placeholder: String::new(),
                        })
                        .secret()
                        .visible_when(Condition::True(KeyRef::new(HTTP_AUTH))),
                ],
            )
            .visible_when(manual()),
        )
        .section(
            SectionSpec::new(
                "Exceptions",
                vec![
                    RowSpec::key(IGNORE, "Ignore hosts")
                        .summary("Hosts and networks reached without the proxy"),
                ],
            )
            .visible_when(Condition::Any(vec![
                manual(),
                Condition::Equals(KeyRef::new(MODE), "auto"),
            ])),
        )
}

#[cfg(test)]
mod tests;
