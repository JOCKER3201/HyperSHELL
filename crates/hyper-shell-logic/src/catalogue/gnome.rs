// hyper-shell, no QML counterpart.
//
// The settings the settings app shows that used to be GNOME's dconf keys (`org.gnome.desktop.*` and
// `org.gnome.system.*`), now keys of hyper-shell.lua in topic sections. Their types and defaults are written by hand
// (values, not GNOME's description text). Each key's legacy id is the dconf path the settings app used, and, unless
// it says otherwise, that is also where the bridge writes the key's value for GTK applications.
//
// Not bridged: every key of `notifications` (desktop-only settings; applications and GNOME tools write there),
// `appearance.cursor_theme` and `appearance.cursor_size` (the compositor's own cursor sync is their only writer) and
// the proxy password (a secret).

use super::spec::{Spec, boolean, choice, double_in, int32, int32_in, string, strings, uint32};

/// The dconf directory of the relocatable per-application notification schema; `*` stands for the application's
/// settings id (`canonical_app_id`).
pub const APPLICATION_DIR_PATTERN: &str = "/org/gnome/desktop/notifications/application/*/";

macro_rules! interface {
    ($key:literal) => {
        concat!("/org/gnome/desktop/interface/", $key)
    };
}

macro_rules! application {
    ($key:literal) => {
        concat!("/org/gnome/desktop/notifications/application/*/", $key)
    };
}

macro_rules! proxy {
    ($key:literal) => {
        concat!("/system/proxy/", $key)
    };
}

pub(super) fn keys() -> Vec<Spec> {
    let mut keys = Vec::new();
    keys.extend(appearance());
    keys.extend(accessibility());
    keys.extend(mouse());
    keys.extend(sound());
    keys.extend(privacy());
    keys.extend(clock_and_region());
    keys.extend(notifications());
    keys.extend(proxy());
    keys
}

fn appearance() -> Vec<Spec> {
    vec![
        string("appearance.gtk_theme", "Adwaita", "The theme of GTK applications")
            .gnome(interface!("gtk-theme")),
        string("appearance.icon_theme", "Adwaita", "The icon theme")
            .describe("Follows into the shell's icons and, through the bridge, into GTK applications.")
            .gnome(interface!("icon-theme")),
        string("appearance.cursor_theme", "Adwaita", "The cursor theme")
            .describe("Applied to the compositor by the shell; the compositor's cursor sync writes it to dconf.")
            .gnome(interface!("cursor-theme"))
            .unbridged(),
        int32("appearance.cursor_size", 24, "The cursor size in pixels")
            .describe("Applied to the compositor by the shell; the compositor's cursor sync writes it to dconf.")
            .gnome(interface!("cursor-size"))
            .unbridged(),
        string("appearance.font", "Adwaita Sans 11", "The interface font")
            .gnome(interface!("font-name")),
        string(
            "appearance.document_font",
            "Adwaita Sans 12",
            "The font of documents",
        )
        .gnome(interface!("document-font-name")),
        string(
            "appearance.monospace_font",
            "Adwaita Mono 11",
            "The monospace font",
        )
        .gnome(interface!("monospace-font-name")),
        choice(
            "appearance.font_rendering",
            &["automatic", "manual"],
            "automatic",
            "Whether font rendering follows the display or the settings below",
        )
        .gnome(interface!("font-rendering")),
        choice(
            "appearance.font_antialiasing",
            &["none", "grayscale", "rgba"],
            "grayscale",
            "How glyph edges are smoothed",
        )
        .gnome(interface!("font-antialiasing")),
        choice(
            "appearance.font_hinting",
            &["none", "slight", "medium", "full"],
            "slight",
            "How strongly glyphs are fitted to the pixel grid",
        )
        .gnome(interface!("font-hinting")),
        choice(
            "appearance.font_rgba_order",
            &["rgba", "rgb", "bgr", "vrgb", "vbgr"],
            "rgb",
            "The order of the sub-pixels with rgba antialiasing",
        )
        .gnome(interface!("font-rgba-order")),
        double_in(
            "appearance.text_scaling_factor",
            1.0,
            0.5,
            3.0,
            "The scale of text in GTK applications",
        )
        .gnome(interface!("text-scaling-factor")),
        boolean(
            "appearance.enable_animations",
            true,
            "Whether windows and controls animate",
        )
        .describe("Off is the settings app's Reduce animation.")
        .gnome(interface!("enable-animations")),
        boolean(
            "appearance.overlay_scrolling",
            true,
            "Whether scroll bars show only while scrolling",
        )
        .gnome(interface!("overlay-scrolling")),
        boolean(
            "appearance.show_battery_percentage",
            false,
            "Whether the battery's charge is shown as a number",
        )
        .gnome(interface!("show-battery-percentage")),
    ]
}

fn accessibility() -> Vec<Spec> {
    vec![
        boolean("accessibility.high_contrast", false, "High contrast")
            .gnome("/org/gnome/desktop/a11y/interface/high-contrast"),
        boolean("accessibility.screen_reader", false, "Screen reader")
            .gnome("/org/gnome/desktop/a11y/applications/screen-reader-enabled"),
        boolean("accessibility.screen_keyboard", false, "Screen keyboard")
            .gnome("/org/gnome/desktop/a11y/applications/screen-keyboard-enabled"),
        boolean("accessibility.toggle_keys", false, "Sound keys")
            .describe("Beeps when Caps Lock or Num Lock is switched.")
            .gnome("/org/gnome/desktop/a11y/keyboard/togglekeys-enable"),
        boolean("accessibility.visual_bell", false, "Visual alerts")
            .gnome("/org/gnome/desktop/wm/preferences/visual-bell"),
        boolean("accessibility.locate_pointer", false, "Locate pointer")
            .gnome(interface!("locate-pointer")),
        boolean("accessibility.cursor_blink", true, "Cursor blinking")
            .gnome(interface!("cursor-blink")),
        int32_in(
            "accessibility.cursor_blink_time",
            1200,
            100,
            2500,
            "The length of one cursor blink in milliseconds",
        )
        .gnome(interface!("cursor-blink-time")),
    ]
}

fn mouse() -> Vec<Spec> {
    vec![
        int32(
            "mouse.double_click",
            400,
            "The longest time between two clicks of a double click, in milliseconds",
        )
        .gnome("/org/gnome/desktop/peripherals/mouse/double-click"),
    ]
}

fn sound() -> Vec<Spec> {
    vec![
        boolean("sound.event_sounds", true, "Whether events play sounds")
            .gnome("/org/gnome/desktop/sound/event-sounds"),
        string("sound.theme_name", "freedesktop", "The sound theme")
            .gnome("/org/gnome/desktop/sound/theme-name"),
        boolean(
            "sound.input_feedback_sounds",
            false,
            "Whether input events play sounds",
        )
        .gnome("/org/gnome/desktop/sound/input-feedback-sounds"),
        boolean(
            "sound.allow_volume_above_100_percent",
            false,
            "Whether the volume may go above 100 percent",
        )
        .gnome("/org/gnome/desktop/sound/allow-volume-above-100-percent"),
    ]
}

fn privacy() -> Vec<Spec> {
    vec![
        boolean(
            "privacy.remember_recent_files",
            true,
            "Whether recently used files are remembered",
        )
        .gnome("/org/gnome/desktop/privacy/remember-recent-files"),
        int32(
            "privacy.recent_files_max_age",
            -1,
            "How many days recently used files are remembered",
        )
        .describe("-1 remembers them until they are cleared.")
        .gnome("/org/gnome/desktop/privacy/recent-files-max-age"),
        boolean(
            "privacy.remove_old_trash_files",
            false,
            "Whether old files in the trash are deleted",
        )
        .gnome("/org/gnome/desktop/privacy/remove-old-trash-files"),
        boolean(
            "privacy.remove_old_temp_files",
            false,
            "Whether old temporary files are deleted",
        )
        .gnome("/org/gnome/desktop/privacy/remove-old-temp-files"),
        uint32(
            "privacy.old_files_age",
            30,
            "The age in days after which trash and temporary files count as old",
        )
        .gnome("/org/gnome/desktop/privacy/old-files-age"),
    ]
}

fn clock_and_region() -> Vec<Spec> {
    vec![
        choice(
            "clock.format",
            &["24h", "12h"],
            "24h",
            "Whether the clock shows 24 or 12 hours",
        )
        .gnome(interface!("clock-format")),
        boolean(
            "clock.automatic_timezone",
            false,
            "Whether the time zone follows the location",
        )
        .gnome("/org/gnome/desktop/datetime/automatic-timezone"),
        boolean(
            "clock.week_numbers",
            false,
            "Whether calendars show week numbers",
        )
        .gnome("/org/gnome/desktop/calendar/show-weekdate"),
        string(
            "region.formats",
            "",
            "The locale of dates, numbers and currency; empty follows the language",
        )
        .gnome("/system/locale/region"),
    ]
}

fn notifications() -> Vec<Spec> {
    vec![
        boolean(
            "notifications.show_banners",
            true,
            "Whether new notifications pop up",
        )
        .gnome("/org/gnome/desktop/notifications/show-banners")
        .unbridged(),
        boolean(
            "notifications.show_in_lock_screen",
            true,
            "Whether the lock screen lists notifications",
        )
        .gnome("/org/gnome/desktop/notifications/show-in-lock-screen")
        .unbridged(),
        // The per-application schema is relocatable: one set of keys per application, named by the application's
        // settings id (`canonical_app_id`). `*` is the map position.
        boolean(
            "notifications.apps.*.enable",
            true,
            "Whether the application may send notifications",
        )
        .legacy(application!("enable")),
        boolean(
            "notifications.apps.*.show_banners",
            true,
            "Whether the application's notifications pop up",
        )
        .legacy(application!("show-banners")),
        boolean(
            "notifications.apps.*.show_in_lock_screen",
            true,
            "Whether the lock screen lists the application's notifications",
        )
        .legacy(application!("show-in-lock-screen")),
        boolean(
            "notifications.apps.*.details_in_lock_screen",
            false,
            "Whether the lock screen shows the content of the application's notifications",
        )
        .legacy(application!("details-in-lock-screen")),
    ]
}

fn proxy() -> Vec<Spec> {
    let port = |path: &'static str, default: i64, summary: &'static str| {
        int32_in(path, default, 0, 65535, summary)
    };
    vec![
        choice(
            "proxy.mode",
            &["none", "manual", "auto"],
            "none",
            "How applications find a proxy",
        )
        .gnome(proxy!("mode")),
        string(
            "proxy.autoconfig_url",
            "",
            "The address of the proxy configuration script",
        )
        .gnome(proxy!("autoconfig-url")),
        strings(
            "proxy.ignore_hosts",
            &["localhost", "127.0.0.0/8", "::1"],
            "The hosts that are reached without the proxy",
        )
        .gnome(proxy!("ignore-hosts")),
        boolean(
            "proxy.use_same_proxy",
            true,
            "Whether every protocol uses the HTTP proxy",
        )
        .gnome(proxy!("use-same-proxy")),
        string("proxy.http.host", "", "The HTTP proxy's host").gnome(proxy!("http/host")),
        port("proxy.http.port", 8080, "The HTTP proxy's port").gnome(proxy!("http/port")),
        boolean(
            "proxy.http.use_authentication",
            false,
            "Whether the HTTP proxy asks for a user name and password",
        )
        .gnome(proxy!("http/use-authentication")),
        string(
            "proxy.http.authentication_user",
            "",
            "The user name of the HTTP proxy",
        )
        .gnome(proxy!("http/authentication-user")),
        // A secret: it is never stored in a Lua file and the bridge never touches it. The settings app writes it
        // straight to this dconf key, where GIO reads it, and reads it from there. The catalogue entry exists so
        // that the key has a path, a type and a legacy id like every other row.
        string(
            "proxy.http.authentication_password",
            "",
            "The password of the HTTP proxy",
        )
        .describe("A secret: kept in dconf, written there by the settings app, never stored in a Lua file.")
        .gnome(proxy!("http/authentication-password"))
        .unbridged()
        .secret(),
        string("proxy.https.host", "", "The HTTPS proxy's host").gnome(proxy!("https/host")),
        port("proxy.https.port", 0, "The HTTPS proxy's port").gnome(proxy!("https/port")),
        string("proxy.ftp.host", "", "The FTP proxy's host").gnome(proxy!("ftp/host")),
        port("proxy.ftp.port", 0, "The FTP proxy's port").gnome(proxy!("ftp/port")),
        string("proxy.socks.host", "", "The SOCKS proxy's host").gnome(proxy!("socks/host")),
        port("proxy.socks.port", 0, "The SOCKS proxy's port").gnome(proxy!("socks/port")),
    ]
}
