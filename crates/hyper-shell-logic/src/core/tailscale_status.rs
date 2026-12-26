// Ported from hyper-shell (Apache-2.0):
//   Core/js/tailscaleStatus.js
//   tests/qml/tst_tailscale_status.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: `summary` takes a `serde_json::Value` that is the parsed status or its JSON text; the state is `State` (its
// `self` is `self_peer`); `Date.parse` reads the ISO 8601 / RFC 3339 form that tailscale prints and RFC 2822 dates (a
// date-time without an offset is read in the local time zone, a date alone in UTC; other formats Qt's engine accepts
// are not read);
// sorting by host name uses `js::locale_compare`, which approximates `localeCompare`; the regular expression of
// `login_url` is written out.

use serde_json::Value;

use crate::js::{is_space, locale_compare, string_of};

// Tailscale's state for the Tailscale tile and its details (DankMaterialShell's TailscaleWidget): from `tailscale
// status --json` ({BackendState, Self, Peer: {key: {ID, HostName, DNSName, TailscaleIPs, OS, Online, LastSeen}},
// CurrentTailnet: {Name}}). Pure functions, tested in tests/qml/tst_tailscale_status.qml.

// Go's zero time, which tailscale reports as the last sighting of a peer online now.
pub const ZERO_TIME: &str = "0001-01-01T00:00:00Z";
// The backend states (ipn.State) in which the device has to be logged in first (DMS's TailscaleService shows its login
// action for them): a new or expired login, or a login an administrator still has to approve.
pub const LOGIN_STATES: [&str; 2] = ["NeedsLogin", "NeedsMachineAuth"];
// How long `tailscale up` and `tailscale login` wait for the backend to run (their --timeout, which is 0, forever, by
// default): a login left unfinished then ends the program instead of leaving it waiting.
pub const ACTION_TIMEOUT: &str = "300s";

/// A device of the tailnet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Peer {
    pub id: String,
    pub hostname: String,
    pub dns_name: String,
    pub ip: String,
    pub os: String,
    pub online: bool,
    pub last_seen: String,
}

// `String(value ?? "")`
fn text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(value) => string_of(value),
    }
}

// JavaScript's truthiness of a JSON value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn peer_of(peer: &Value) -> Peer {
    let last_seen = match peer.get("LastSeen") {
        Some(last_seen) if truthy(last_seen) && last_seen.as_str() != Some(ZERO_TIME) => {
            string_of(last_seen)
        }
        _ => String::new(),
    };
    let dns_name = text(peer.get("DNSName"));
    Peer {
        id: text(peer.get("ID")),
        hostname: text(peer.get("HostName")),
        dns_name: dns_name.strip_suffix('.').unwrap_or(&dns_name).to_string(),
        // `(peer?.TailscaleIPs ?? [])[0] ?? ""`: the first of a list, or the first character of a string.
        ip: match peer.get("TailscaleIPs") {
            Some(Value::Array(ips)) => ips
                .first()
                .filter(|ip| !ip.is_null())
                .map_or(String::new(), string_of),
            Some(Value::String(text)) => text
                .encode_utf16()
                .next()
                .map_or(String::new(), |unit| String::from_utf16_lossy(&[unit])),
            _ => String::new(),
        },
        os: text(peer.get("OS")),
        online: peer.get("Online") == Some(&Value::Bool(true)),
        last_seen,
    }
}

/// Tailscale's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub connected: bool,
    pub needs_login: bool,
    pub backend_state: String,
    pub tailnet_name: String,
    /// This device (the status's `Self`).
    pub self_peer: Option<Peer>,
    pub peers: Vec<Peer>,
    pub online_count: usize,
}

// {connected, needsLogin, backendState, tailnetName, self, peers, onlineCount}: connected while the backend runs
// (BackendState "Running"), needsLogin in LOGIN_STATES; peers sorted online first, then by host name; onlineCount
// counts this device too, as DMS's onlinePeerCount does. Text is parsed as JSON; anything that is not a status gives a
// disconnected state with no peers.
pub fn summary(json: &Value) -> State {
    let parsed;
    let data = match json {
        Value::String(text) => {
            parsed = serde_json::from_str::<Value>(text).unwrap_or(Value::Null);
            &parsed
        }
        other => other,
    };
    let valid = data.is_object()
        && ["BackendState", "Peer", "Self"]
            .iter()
            .any(|key| data.get(key).is_some());
    let empty = Value::Object(serde_json::Map::new());
    let status = if valid { data } else { &empty };
    let self_peer = status
        .get("Self")
        .filter(|value| truthy(value))
        .map(peer_of);
    let mut peers: Vec<Peer> = match status.get("Peer") {
        Some(Value::Object(map)) => map.values().map(peer_of).collect(),
        Some(Value::Array(list)) => list.iter().map(peer_of).collect(),
        // `Object.values` of a string are its characters, which are no peers: each reads as an empty one.
        Some(Value::String(text)) => text.encode_utf16().map(|_| peer_of(&Value::Null)).collect(),
        _ => Vec::new(),
    };
    peers.sort_by(|a, b| {
        if a.online != b.online {
            return if a.online {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        locale_compare(&a.hostname, &b.hostname)
    });
    let backend_state = text(status.get("BackendState"));
    let online_count = usize::from(self_peer.as_ref().is_some_and(|peer| peer.online))
        + peers.iter().filter(|peer| peer.online).count();
    State {
        connected: backend_state == "Running",
        needs_login: LOGIN_STATES.contains(&backend_state.as_str()),
        backend_state,
        tailnet_name: text(
            status
                .get("CurrentTailnet")
                .and_then(|tailnet| tailnet.get("Name")),
        ),
        self_peer,
        peers,
        online_count,
    }
}

/// The unit of a "last seen" label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Minutes,
    Hours,
    Days,
}

/// A "last seen" label: a value in a unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LastSeen {
    pub unit: Unit,
    pub value: f64,
}

// The days from 1970-01-01 to a civil date (Howard Hinnant's days_from_civil).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146097 + day_of_era - 719468
}

// The digits at the front of the text, as a number, with their count.
fn digits(text: &str, count: usize) -> Option<(i64, &str)> {
    let head = text.get(..count)?;
    if !head.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some((head.parse().ok()?, &text[count..]))
}

// `Date.parse` of an ISO 8601 date or date-time ("2026", "2026-12", "2026-12-20", with "T" or a space and a time
// "HH:MM[:SS[.fff]]" after it, then "Z" or an offset), in milliseconds since the epoch. As Qt's engine reads them, a
// day past the month's end rolls over into the next month, 24:00 is allowed, and the fraction may have any number of
// digits (the milliseconds are the first three).
fn parse_iso_ms(text: &str) -> Option<f64> {
    let (year, rest) = digits(text, 4)?;
    let (month, rest) = match rest.strip_prefix('-') {
        Some(rest) => digits(rest, 2)?,
        None => (1, rest),
    };
    let (day, rest) = match rest.strip_prefix('-') {
        Some(rest) if rest.len() >= 2 => digits(rest, 2)?,
        _ => (1, rest),
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let Some(rest) = rest.strip_prefix(['T', ' ']) else {
        // A date alone is UTC.
        return rest.is_empty().then_some((days * 86_400_000) as f64);
    };
    let (hours, rest) = digits(rest, 2)?;
    let (minutes, rest) = digits(rest.strip_prefix(':')?, 2)?;
    let (seconds, rest) = match rest.strip_prefix(':') {
        Some(rest) => digits(rest, 2)?,
        None => (0, rest),
    };
    let (millis, rest) = match rest.strip_prefix('.') {
        Some(rest) => {
            let length = rest.bytes().take_while(u8::is_ascii_digit).count();
            if length == 0 {
                return None;
            }
            let fraction = format!("{:0<3}", &rest[..length.min(3)]);
            (fraction.parse::<i64>().ok()?, &rest[length..])
        }
        None => (0, rest),
    };
    if hours > 24
        || minutes > 59
        || seconds > 59
        || (hours == 24 && (minutes, seconds, millis) != (0, 0, 0))
    {
        return None;
    }
    let local_seconds = days * 86_400 + hours * 3600 + minutes * 60 + seconds;
    let offset_seconds = match rest {
        "Z" | "z" => 0,
        "" => return local_to_utc_ms(days, hours, minutes, seconds, millis),
        _ => {
            let sign = match rest.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let (offset_hours, rest) = digits(&rest[1..], 2)?;
            let rest = rest.strip_prefix(':').unwrap_or(rest);
            let (offset_minutes, rest) = digits(rest, 2)?;
            if !rest.is_empty() || offset_hours > 23 || offset_minutes > 59 {
                return None;
            }
            sign * (offset_hours * 3600 + offset_minutes * 60)
        }
    };
    Some(((local_seconds - offset_seconds) * 1000 + millis) as f64)
}

// `Date.parse` of an RFC 2822 date ("Mon, 21 Dec 2026 10:00:00 GMT"): the weekday is optional and not checked, the
// seconds are optional, the zone is GMT, UT, UTC, Z or an offset; without one the time is local.
fn parse_rfc2822_ms(text: &str) -> Option<f64> {
    let mut words = text.split_whitespace().peekable();
    if words.peek().is_some_and(|word| word.ends_with(',')) {
        words.next();
    }
    let day: i64 = words.next()?.parse().ok()?;
    let month_name = words.next()?.to_ascii_lowercase();
    let month = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ]
    .iter()
    .position(|name| month_name.starts_with(name))? as i64
        + 1;
    let year: i64 = words.next()?.parse().ok()?;
    let mut clock = words.next()?.split(':');
    let hours: i64 = clock.next()?.parse().ok()?;
    let minutes: i64 = clock.next()?.parse().ok()?;
    let seconds: i64 = clock
        .next()
        .map_or(Some(0), |seconds| seconds.parse().ok())?;
    if clock.next().is_some()
        || !(1..=31).contains(&day)
        || !(0..=24).contains(&hours)
        || !(0..=59).contains(&minutes)
        || !(0..=60).contains(&seconds)
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let local_seconds = days * 86_400 + hours * 3600 + minutes * 60 + seconds;
    let offset_seconds = match words.next() {
        Some("GMT" | "UT" | "UTC" | "Z") => 0,
        None => return local_to_utc_ms(days, hours, minutes, seconds, 0),
        Some(zone) => {
            let sign = match zone.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let (offset_hours, rest) = digits(&zone[1..], 2)?;
            let (offset_minutes, rest) = digits(rest, 2)?;
            if !rest.is_empty() {
                return None;
            }
            sign * (offset_hours * 3600 + offset_minutes * 60)
        }
    };
    words
        .next()
        .is_none()
        .then_some(((local_seconds - offset_seconds) * 1000) as f64)
}

// `Date.parse`: an ISO 8601 date or an RFC 2822 date; anything else Qt's engine reads is not.
fn parse_date_ms(text: &str) -> Option<f64> {
    parse_iso_ms(text).or_else(|| parse_rfc2822_ms(text))
}

// A date-time without an offset is in the local time zone: its milliseconds since the epoch.
fn local_to_utc_ms(days: i64, hours: i64, minutes: i64, seconds: i64, millis: i64) -> Option<f64> {
    // The civil date from the days, for `mktime`.
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let day_of_era = z - era * 146097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    // SAFETY: `tm` is plain data that `mktime` reads and normalizes; the pointer is valid for the call.
    let seconds = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        tm.tm_year = (year - 1900) as _;
        tm.tm_mon = (month - 1) as _;
        tm.tm_mday = day as _;
        tm.tm_hour = hours as _;
        tm.tm_min = minutes as _;
        tm.tm_sec = seconds as _;
        tm.tm_isdst = -1;
        libc::mktime(&mut tm)
    };
    (seconds != -1).then_some(seconds as f64 * 1000.0 + millis as f64)
}

// When a peer was last seen, as {unit: "m" | "h" | "d", value} (TailscaleWidget.formatLastSeen: minutes up to an hour,
// at least one, hours up to a day, then days), or null without a time.
pub fn last_seen_label_parts(iso: &str, now_ms: f64) -> Option<LastSeen> {
    if iso.is_empty() || iso == ZERO_TIME {
        return None;
    }
    let time = parse_date_ms(iso)?;
    let minutes = ((now_ms - time) / 60000.0).floor();
    if minutes < 60.0 {
        return Some(LastSeen {
            unit: Unit::Minutes,
            value: 1.0_f64.max(minutes),
        });
    }
    let hours = (minutes / 60.0).floor();
    if hours < 24.0 {
        return Some(LastSeen {
            unit: Unit::Hours,
            value: hours,
        });
    }
    Some(LastSeen {
        unit: Unit::Days,
        value: (hours / 24.0).floor(),
    })
}

// The first web address in a line the tailscale program printed ("To authenticate, visit:\n\n\thttps://login...",
// "To authorize your machine, visit (as admin):\n\n\thttps://login.tailscale.com/admin/machines"), or "".
pub fn login_url(line: &str) -> String {
    // `/https:\/\/[^\s"'<>]+/`
    const SCHEME: &str = "https://";
    let mut from = 0;
    while let Some(at) = line[from..].find(SCHEME) {
        let start = from + at;
        let body = &line[start + SCHEME.len()..];
        let length = body
            .find(|c: char| is_space(c) || matches!(c, '"' | '\'' | '<' | '>'))
            .unwrap_or(body.len());
        if length > 0 {
            // A sentence's closing punctuation is not part of the address.
            return line[start..start + SCHEME.len() + length]
                .trim_end_matches(['.', ',', ';', ':', '!', '?', ')'])
                .to_string();
        }
        from = start + 1;
    }
    String::new()
}

// The commands run.
pub fn status_command(tailscale: &str) -> Vec<String> {
    vec![
        tailscale.to_string(),
        "status".to_string(),
        "--json".to_string(),
    ]
}

// Connecting waits at most ACTION_TIMEOUT (it waits for a login when one is needed).
pub fn connect_command(tailscale: &str, on: bool) -> Vec<String> {
    if on {
        vec![
            tailscale.to_string(),
            "up".to_string(),
            format!("--timeout={ACTION_TIMEOUT}"),
        ]
    } else {
        vec![tailscale.to_string(), "down".to_string()]
    }
}

// A login (TailscaleService.login): the program prints the address to open and waits for the login to finish.
pub fn login_command(tailscale: &str) -> Vec<String> {
    vec![
        tailscale.to_string(),
        "login".to_string(),
        format!("--timeout={ACTION_TIMEOUT}"),
    ]
}

#[cfg(test)]
mod tests {
    use super as tailscale;
    use super::{LastSeen, Unit};
    use serde_json::{Value, json};

    // Tailscale's state from `tailscale status --json` (DMS TailscaleWidget) and the peers' "last seen" labels.

    fn cli_status() -> Value {
        json!({
            "Version": "1.104.4",
            "BackendState": "Running",
            "Self": { "ID": "n1", "HostName": "laptop", "DNSName": "laptop.example.ts.net.", "TailscaleIPs": ["100.64.0.1"], "OS": "linux", "Online": true, "LastSeen": "0001-01-01T00:00:00Z" },
            "CurrentTailnet": { "Name": "example.org" },
            "Peer": {
                "nodekey:b": { "ID": "n3", "HostName": "server", "TailscaleIPs": ["100.64.0.3"], "OS": "linux", "Online": false, "LastSeen": "2026-12-20T10:00:00Z" },
                "nodekey:a": { "ID": "n2", "HostName": "phone", "TailscaleIPs": ["100.64.0.2"], "OS": "android", "Online": true, "LastSeen": "0001-01-01T00:00:00Z" }
            }
        })
    }

    // `Date.parse("2026-12-23T12:00:00Z")`
    const NOW_MS: f64 = 1_798_027_200_000.0;

    #[test]
    fn cli() {
        let state = tailscale::summary(&json!(cli_status().to_string()));
        assert!(state.connected);
        assert_eq!(state.backend_state, "Running");
        assert_eq!(state.tailnet_name, "example.org");
        let me = state.self_peer.as_ref().unwrap();
        assert_eq!(me.hostname, "laptop");
        assert_eq!(me.dns_name, "laptop.example.ts.net", "the root dot dropped");
        let hostnames: Vec<&str> = state.peers.iter().map(|p| p.hostname.as_str()).collect();
        assert_eq!(hostnames, ["phone", "server"], "online first");
        assert_eq!(state.peers[0].last_seen, "", "Go's zero time is no time");
        assert_eq!(state.peers[1].ip, "100.64.0.3");
        assert_eq!(state.online_count, 2, "this device counts, as in DMS");
    }

    #[test]
    fn stopped() {
        let state = tailscale::summary(&json!({
            "BackendState": "Stopped", "Self": { "HostName": "laptop", "Online": false }, "Peer": null
        }));
        assert!(!state.connected);
        assert_eq!(state.peers, []);
        assert_eq!(state.online_count, 0);
    }

    #[test]
    fn not_a_status() {
        // JSON that is not a status (an error object, a list) is a stopped Tailscale.
        assert!(!tailscale::summary(&json!({ "error": "x" })).connected);
        assert!(!tailscale::summary(&json!([])).connected);
        assert_eq!(
            tailscale::summary(&json!({ "connected": true, "peers": [{ "hostname": "desk" }] }))
                .peers,
            []
        );
    }

    #[test]
    fn garbage() {
        let state = tailscale::summary(&json!("failed to connect to local tailscaled"));
        assert!(!state.connected);
        assert_eq!(state.peers, []);
        assert_eq!(tailscale::summary(&json!(null)).online_count, 0);
    }

    #[test]
    fn last_seen() {
        let now = tailscale::parse_date_ms("2026-12-23T12:00:00Z").unwrap();
        assert_eq!(now, NOW_MS);
        let parts = |iso| tailscale::last_seen_label_parts(iso, now);
        let seen = |unit, value| Some(LastSeen { unit, value });
        assert_eq!(
            parts("2026-12-23T11:59:50Z"),
            seen(Unit::Minutes, 1.0),
            "at least a minute"
        );
        assert_eq!(parts("2026-12-23T11:15:00Z"), seen(Unit::Minutes, 45.0));
        assert_eq!(parts("2026-12-23T07:00:00Z"), seen(Unit::Hours, 5.0));
        assert_eq!(parts("2026-12-20T10:00:00Z"), seen(Unit::Days, 3.0));
        assert_eq!(parts(""), None);
        assert_eq!(parts("0001-01-01T00:00:00Z"), None);
        assert_eq!(parts("not a time"), None);
    }

    // A logged-out or expired device needs a login, not a plain `tailscale up`.
    #[test]
    fn needs_login() {
        for backend in ["NeedsLogin", "NeedsMachineAuth"] {
            let state = tailscale::summary(
                &json!({ "BackendState": backend, "Self": { "HostName": "laptop" } }),
            );
            assert!(state.needs_login, "{backend}");
            assert!(!state.connected, "{backend}");
        }
        assert!(!tailscale::summary(&cli_status()).needs_login);
        assert!(!tailscale::summary(&json!({ "BackendState": "Stopped" })).needs_login);
    }

    #[test]
    fn login_url() {
        assert_eq!(
            tailscale::login_url("\thttps://login.tailscale.com/a/1a2b3c4d"),
            "https://login.tailscale.com/a/1a2b3c4d"
        );
        assert_eq!(tailscale::login_url("To authenticate, visit:"), "");
        assert_eq!(
            tailscale::login_url("visit (as admin): https://login.tailscale.com/admin/machines."),
            "https://login.tailscale.com/admin/machines",
            "the full stop dropped"
        );
        assert_eq!(tailscale::login_url(""), "");
    }

    #[test]
    fn commands() {
        assert_eq!(
            tailscale::status_command("tailscale"),
            ["tailscale", "status", "--json"]
        );
        assert_eq!(
            tailscale::connect_command("/mock/tailscale", true),
            ["/mock/tailscale", "up", "--timeout=300s"]
        );
        assert_eq!(
            tailscale::connect_command("tailscale", false),
            ["tailscale", "down"]
        );
        assert_eq!(
            tailscale::login_command("tailscale"),
            ["tailscale", "login", "--timeout=300s"]
        );
    }

    // What Qt's `Date.parse` gives for the forms it reads without a zone database (observed in Qt 6).
    #[test]
    fn date_forms() {
        let ms = |text| tailscale::parse_date_ms(text);
        assert_eq!(
            ms("2026-12-20T10:00:00.123456789Z"),
            Some(1_797_760_800_123.0)
        );
        assert_eq!(ms("2026-12-20T10:00:00+02:00"), Some(1_797_753_600_000.0));
        assert_eq!(ms("2026-12-20"), Some(1_797_724_800_000.0));
        assert_eq!(ms("2026-12-20T10:00Z"), Some(1_797_760_800_000.0));
        assert_eq!(ms("2026-12-20T10:00:00.5-0130"), Some(1_797_766_200_500.0));
        assert_eq!(ms("2026-02-30T10:00:00Z"), Some(1_772_445_600_000.0));
        assert_eq!(
            ms("Mon, 21 Dec 2026 10:00:00 GMT"),
            Some(1_797_847_200_000.0)
        );
        assert_eq!(ms("2026-12-20T24:00:00Z"), Some(1_797_811_200_000.0));
        assert_eq!(ms("2026-12-20T10:00:00z"), Some(1_797_760_800_000.0));
        assert_eq!(ms("2026-12"), Some(1_796_083_200_000.0));
        assert_eq!(ms("2026"), Some(1_767_225_600_000.0));
        assert_eq!(ms("not a time"), None);
        assert_eq!(ms("2026-13-01"), None);
    }
}
