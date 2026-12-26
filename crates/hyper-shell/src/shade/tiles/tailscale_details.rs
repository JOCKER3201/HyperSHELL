// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/TailscaleDetails.qml
// See LICENSES/Apache-2.0.txt.
//
// The Tailscale tile's details (DankMaterialShell's TailscaleWidget detail content): the connection with the tailnet's
// name and a refresh button; then the devices of the tailnet, this one first, the online ones next: each with its
// address, its system and when it was last seen (TailscaleWidget.formatLastSeen).
//
// PORT: the Loader is made at once (QsDetailsHost gives the tile and the profile with `DetailsArgs`). The ListView's
// model follows the peers by id. `Qt.openUrlExternally(url)` is what docs/SHELL.md ("Native replacements") makes of it
// for TailscaleState: the default application of `x-scheme-handler/<scheme>` (hypertk-svc-desktop's mimeapps), launched
// with the URL, else `xdg-open URL` (`open_url_externally` below).
//
// Owner: p2-tiles-network.

use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::tailscale_status::{Peer, Unit, last_seen_label_parts};
use hypertk::input::DeviceSet;
use hypertk::model::model_from_prop;
use hypertk::text::Wrap;
use hypertk::{
    BoundsBehavior, Column, Delegate, HAlign, Item, ListView, Memo, Prop, Text, Timer, VAlign,
};

use crate::core::now_ms;
use crate::core::tailscale_state::TailscaleState;
use crate::shade::tiles::hotspot_details::details_row::{DetailsRow, row_height, section_label};
use crate::shade::tiles::qs_tile_def::{DetailsArgs, DetailsFactory, TileDetailsView};
use crate::widgets::icon;
use crate::widgets::round_icon_button::RoundIconButton;

/// How often the "last seen" labels count on: `Timer { interval: 60000 }`.
const NOW_INTERVAL: Duration = Duration::from_secs(60);

/// TailscaleDetails.qml: the tile's details under QsDetailsHost's title row.
pub struct TailscaleDetails {
    pub item: Item,
    /// `tile`, `profile`, `maxListHeight`.
    pub args: DetailsArgs,
    /// `now`: the clock the peers' "last seen" labels count from, every minute (TailscaleDetails.qml's timer).
    #[allow(
        dead_code,
        reason = "the QML's `now`, public as the contract has it; the unit tests set it"
    )]
    pub now: Prop<f64>,
    tailscale: Rc<TailscaleState>,
    /// `peers`: this device first, then the others as `tailscaleStatus.summary` sorts them.
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    peers: Memo<Vec<Peer>>,
    /// The list's rows: the model follows this prop by a weak subscription, so the view keeps it.
    #[allow(
        dead_code,
        reason = "kept so that the list's model keeps following the peers"
    )]
    peer_rows: Prop<Vec<Peer>>,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    column: Column,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    status_row: Rc<DetailsRow>,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    refresh_button: Rc<RoundIconButton>,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    login_row: Rc<DetailsRow>,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    section: Text,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    empty_text: Text,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    list: ListView<Peer>,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    error_text: Text,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    timer: Timer,
}

impl TailscaleDetails {
    pub fn new(args: &DetailsArgs) -> Rc<TailscaleDetails> {
        let shell = args.shell.clone();
        let profile = args.profile.clone();
        let theme = shell.theme.clone();
        let tailscale = shell.tailscale_state();
        let dp = {
            let profile = profile.clone();
            move |value: f64| profile.dp(value)
        };
        let rows = row_height(&profile);
        let now = Prop::new(now_ms());
        let peers = {
            let tailscale = tailscale.clone();
            Memo::new(move || {
                tailscale.state.with(|status| {
                    status
                        .self_peer
                        .iter()
                        .chain(status.peers.iter())
                        .cloned()
                        .collect::<Vec<Peer>>()
                })
            })
        };

        let timer = Timer::with_interval(NOW_INTERVAL);
        timer.repeat.set(true);
        {
            let now = now.clone();
            timer.triggered.connect(move |_| now.set(now_ms())).detach();
        }
        timer.running.set(true);

        let item = Item::new();
        let column = Column::new();
        item.add_child(&column);
        {
            let width = item.width.clone();
            column.width.bind(move || width.get());
        }
        {
            let dp = dp.clone();
            column.spacing.bind(move || dp(8.0) as f32);
        }
        {
            let height = column.implicit_height.clone();
            item.implicit_height.bind(move || height.get());
        }
        let full_width = |child: &Item| {
            let width = column.width.clone();
            child.width.bind(move || width.get());
        };

        // The connection.
        let status_row = DetailsRow::new(&shell, &profile, &rows);
        column.add_child(&status_row.item);
        full_width(&status_row.item);
        status_row.clickable.set(false);
        {
            let tailscale = tailscale.clone();
            status_row
                .highlighted
                .bind(move || tailscale.connected.get());
        }
        status_row.icon.set("device_hub".to_owned());
        {
            let tailscale = tailscale.clone();
            status_row.title.bind(move || {
                if tailscale.connected.get() {
                    "Connected"
                } else if tailscale.needs_login.get() {
                    "Logged out"
                } else {
                    "Disconnected"
                }
                .to_owned()
            });
        }
        {
            let tailscale = tailscale.clone();
            status_row.subtitle.bind(move || {
                if tailscale.connected.get() {
                    tailscale.state.with(|status| status.tailnet_name.clone())
                } else if tailscale.action.get() == "login" {
                    "Waiting for the login in the browser".to_owned()
                } else {
                    String::new()
                }
            });
        }
        let refresh_button = RoundIconButton::new(&shell, profile.clone());
        status_row.trailing.add_child(&refresh_button.item);
        {
            let (row, button) = (
                status_row.trailing.height.clone(),
                refresh_button.item.height.clone(),
            );
            refresh_button
                .item
                .y
                .bind(move || (row.get() - button.get()) / 2.0);
        }
        refresh_button.icon.set("sync".to_owned());
        refresh_button.label.set("Refresh".to_owned());
        {
            let tailscale = tailscale.clone();
            refresh_button
                .clicked
                .connect(move |_| tailscale.refresh())
                .detach();
        }

        // TailscaleService.login: the login page opens in the browser; while the login waits, its address stays here
        // to open again.
        let login_row = DetailsRow::new(&shell, &profile, &rows);
        column.add_child(&login_row.item);
        full_width(&login_row.item);
        {
            let tailscale = tailscale.clone();
            login_row.item.visible.bind(move || {
                tailscale.needs_login.get() || tailscale.auth_url.with(|url| !url.is_empty())
            });
        }
        login_row.icon.set("login".to_owned());
        {
            let tailscale = tailscale.clone();
            login_row.title.bind(move || {
                if tailscale.auth_url.with(|url| !url.is_empty()) {
                    "Open the login page"
                } else {
                    "Log in"
                }
                .to_owned()
            });
        }
        {
            let tailscale = tailscale.clone();
            login_row.subtitle.bind(move || tailscale.auth_url.get());
        }

        let section = section_label(&shell, &profile);
        column.add_child(&section);
        full_width(&section);
        section.text.set("Devices".to_owned());
        {
            let peers = peers.clone();
            section
                .visible
                .bind(move || peers.with(|peers| !peers.is_empty()));
        }

        let empty_text = icon::text(&shell);
        column.add_child(&empty_text);
        full_width(&empty_text);
        {
            let rows = rows.clone();
            empty_text.height.bind(move || rows.get() as f32);
        }
        {
            let peers = peers.clone();
            empty_text.visible.bind(move || peers.with(Vec::is_empty));
        }
        empty_text.vertical_alignment.set(VAlign::Center);
        empty_text.horizontal_alignment.set(HAlign::Center);
        empty_text.text.set("No peers found".to_owned());
        {
            let theme = theme.clone();
            empty_text
                .color
                .bind(move || theme.surface_variant_text.get());
        }
        {
            let dp = dp.clone();
            empty_text
                .font_size
                .bind(move || icon::pixel_size(dp(14.0)));
        }

        Rc::new_cyclic(|this: &Weak<TailscaleDetails>| {
            let peer_rows = {
                let peers = peers.clone();
                Prop::bound(move || peers.get())
            };
            let list_width: Prop<f32> = Prop::new(0.0);
            let list = {
                let (shell, profile, rows, tailscale, peers, now, list_width) = (
                    shell.clone(),
                    profile.clone(),
                    rows.clone(),
                    tailscale.clone(),
                    peers.clone(),
                    now.clone(),
                    list_width.clone(),
                );
                ListView::new(move |delegate: &Delegate<Peer>| {
                    let row = DetailsRow::new(&shell, &profile, &rows);
                    {
                        let list_width = list_width.clone();
                        row.item.width.bind(move || list_width.get());
                    }
                    row.clickable.set(false);
                    let is_self = {
                        let (data, tailscale) = (delegate.data.clone(), tailscale.clone());
                        Memo::new(move || {
                            tailscale.state.with(|status| {
                                status
                                    .self_peer
                                    .as_ref()
                                    .is_some_and(|me| data.with(|peer| peer.id == me.id))
                            })
                        })
                    };
                    {
                        let index = delegate.index.clone();
                        row.first.bind(move || index.get() == 0);
                    }
                    {
                        let (index, peers) = (delegate.index.clone(), peers.clone());
                        row.last
                            .bind(move || index.get() + 1 == peers.with(Vec::len));
                    }
                    {
                        let is_self = is_self.clone();
                        row.highlighted.bind(move || is_self.get());
                    }
                    {
                        let data = delegate.data.clone();
                        row.icon.bind(move || {
                            if data.with(|peer| is_phone(&peer.os)) {
                                "smartphone"
                            } else {
                                "computer"
                            }
                            .to_owned()
                        });
                    }
                    {
                        let (data, is_self) = (delegate.data.clone(), is_self.clone());
                        row.title.bind(move || {
                            let hostname = data.with(|peer| peer.hostname.clone());
                            if is_self.get() {
                                format!("{hostname} (this device)")
                            } else {
                                hostname
                            }
                        });
                    }
                    {
                        let (data, now) = (delegate.data.clone(), now.clone());
                        row.subtitle
                            .bind(move || data.with(|peer| subtitle_of(peer, now.get())));
                    }
                    let item = row.item.clone();
                    item.scope().on_drop(move || drop(row));
                    item
                })
            };
            column.add_child(&list);
            {
                let width = column.width.clone();
                list.width.bind(move || width.get());
            }
            {
                let width = list.width.clone();
                list_width.bind(move || width.get());
            }
            {
                // `Math.min(contentHeight, Math.max(rowHeight * 2, maxListHeight - y))`
                let (content, rows, max, y) = (
                    list.flickable.content_height.clone(),
                    rows.clone(),
                    args.max_list_height.clone(),
                    list.y.clone(),
                );
                list.height.bind(move || {
                    content
                        .get()
                        .min((rows.get() * 2.0).max(max.get() - f64::from(y.get())) as f32)
                });
            }
            {
                let peers = peers.clone();
                list.visible
                    .bind(move || peers.with(|peers| !peers.is_empty()));
            }
            list.clip.set(true);
            {
                let dp = dp.clone();
                list.spacing.bind(move || dp(2.0) as f32);
            }
            list.flickable
                .bounds_behavior
                .set(BoundsBehavior::StopAtBounds);
            {
                let (content, height) =
                    (list.flickable.content_height.clone(), list.height.clone());
                list.flickable
                    .interactive
                    .bind(move || content.get() > height.get());
            }
            list.flickable.drag_devices.set(DeviceSet::TOUCH);
            list.model
                .set(Some(model_from_prop(&peer_rows, |peer: &Peer| {
                    peer.id.clone()
                })));

            let error_text = icon::text(&shell);
            column.add_child(&error_text);
            {
                let width = column.width.clone();
                error_text.width.bind(move || width.get());
            }
            {
                let tailscale = tailscale.clone();
                error_text
                    .visible
                    .bind(move || tailscale.last_error.with(|error| !error.is_empty()));
            }
            error_text.wrap_mode.set(Wrap::WordOrAnywhere);
            {
                let tailscale = tailscale.clone();
                error_text.text.bind(move || tailscale.last_error.get());
            }
            {
                let theme = theme.clone();
                error_text.color.bind(move || theme.error.get());
            }
            {
                let dp = dp.clone();
                error_text
                    .font_size
                    .bind(move || icon::pixel_size(dp(13.0)));
            }

            {
                let this = this.clone();
                login_row
                    .clicked
                    .connect(move |_| {
                        if let Some(details) = this.upgrade() {
                            details.open_login();
                        }
                    })
                    .detach();
            }

            TailscaleDetails {
                item,
                args: args.clone(),
                now,
                tailscale,
                peers,
                peer_rows,
                column,
                status_row,
                refresh_button,
                login_row,
                section,
                empty_text,
                list,
                error_text,
                timer,
            }
        })
    }

    /// The login row's tap: the login page again while one waits, else a login through the tile's `run`.
    fn open_login(&self) {
        let url = self.tailscale.auth_url.get_untracked();
        if !url.is_empty() {
            open_url_externally(&url);
        } else {
            let tailscale = self.tailscale.clone();
            self.args
                .tile
                .run("log in to Tailscale", move || tailscale.login());
        }
    }
}

/// `/android|ios/i.test(os)`.
fn is_phone(os: &str) -> bool {
    let os = os.to_lowercase();
    os.contains("android") || os.contains("ios")
}

/// `lastSeen(peer)` at the time `now` (ms): "last seen 5m ago", or "" without a time.
fn last_seen(peer: &Peer, now: f64) -> String {
    let Some(parts) = last_seen_label_parts(&peer.last_seen, now) else {
        return String::new();
    };
    let value = hyper_shell_logic::js::number_to_string(parts.value);
    let ago = match parts.unit {
        Unit::Minutes => format!("{value}m ago"),
        Unit::Hours => format!("{value}h ago"),
        Unit::Days => format!("{value}d ago"),
    };
    format!("last seen {ago}")
}

/// `subtitleOf(peer)` at the time `now` (ms): the address, the system and online or when last seen, joined by " · ".
fn subtitle_of(peer: &Peer, now: f64) -> String {
    let mut parts = Vec::new();
    if !peer.ip.is_empty() {
        parts.push(peer.ip.clone());
    }
    if !peer.os.is_empty() {
        parts.push(peer.os.clone());
    }
    parts.push(if peer.online {
        "online".to_owned()
    } else {
        let seen = last_seen(peer, now);
        if seen.is_empty() {
            "offline".to_owned()
        } else {
            seen
        }
    });
    parts.join(" · ")
}

/// `Qt.openUrlExternally(url)`: the default application of `x-scheme-handler/<scheme>` (the user's `mimeapps.list`s
/// and the installed desktop entries), launched with the URL; else `xdg-open URL`. Failures are logged.
fn open_url_externally(url: &str) {
    use hypertk_svc_desktop::applications::{application_dirs, current_desktops};
    use hypertk_svc_desktop::{AppCatalog, LaunchOptions, MimeApps, ProcessBuilder};

    let Some(event_loop) = hypertk::core::EventLoop::current() else {
        log::warn!("quick settings: no event loop to open {url}");
        return;
    };
    let scheme = url.split_once(':').map_or("", |(scheme, _)| scheme);
    let xdg = hypertk::core::xdg::XdgDirs::from_env();
    let desktops = current_desktops(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref());
    let catalog = AppCatalog::scan(&application_dirs(&xdg), None);
    let mime = format!("x-scheme-handler/{}", scheme.to_lowercase());
    let entry = MimeApps::load(&xdg, &desktops)
        .default_for(&mime, &catalog)
        .and_then(|id| catalog.get(&id).cloned());
    if let Some(entry) = entry {
        let options = LaunchOptions {
            urls: vec![url.to_owned()],
            ..LaunchOptions::default()
        };
        match hypertk_svc_desktop::launch(&event_loop, &entry, &options) {
            Ok(_) => return,
            Err(error) => log::warn!(
                "quick settings: {} could not open the page: {error}",
                entry.id
            ),
        }
    }
    let mut builder = ProcessBuilder::new(["xdg-open", url]);
    builder.new_session = true;
    match hypertk_svc_desktop::Process::spawn(&event_loop, builder) {
        Ok(process) => process.detach(),
        Err(error) => log::warn!("quick settings: xdg-open failed: {error}"),
    }
}

impl TileDetailsView for TailscaleDetails {
    fn item(&self) -> &Item {
        &self.item
    }
}

/// The tile's `details` factory.
pub fn factory() -> DetailsFactory {
    Rc::new(|args: &DetailsArgs| TailscaleDetails::new(args) as Rc<dyn TileDetailsView>)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::Shell;
    use crate::shade::tiles::internet_tile::test_support::{
        details_args, event_loop, fixture_tailscale, headless_with, program_log, run_for,
        run_until, test_dir,
    };
    use crate::shade::tiles::qs_tile_def::QsTileDef;
    use crate::shade::tiles::tailscale_tile;

    /// `Date.parse("2026-12-23T12:00:00Z")` (the P0 tests' clock).
    const NOW_MS: f64 = 1_798_027_200_000.0;

    fn setup(
        name: &str,
        initial: &str,
        dry_run: bool,
    ) -> (Shell, std::path::PathBuf, Rc<QsTileDef>) {
        let dir = test_dir(name);
        let tailscale = fixture_tailscale(&dir, initial);
        let shell = headless_with(|hooks| {
            hooks.tailscale = Some(tailscale.clone());
            hooks.dev_dryrun = dry_run;
        });
        let tile = tailscale_tile::new(&shell, "tailscale");
        (shell, dir, tile)
    }

    fn rows(details: &TailscaleDetails) -> Vec<String> {
        (0..details.list.count.get())
            .filter_map(|index| details.list.item_at_index(index))
            .map(|item| item.accessible().name.get())
            .collect()
    }

    #[test]
    fn the_tailnet_and_its_devices() {
        let event_loop = event_loop();
        let (shell, _dir, tile) = setup("tailscale-details", "running.json", false);
        let tailscale = shell.tailscale_state();
        run_until(&event_loop, "the status", || tailscale.connected.get());
        let window = HeadlessWindow::new(Size::new(400.0, 800.0));
        let details = TailscaleDetails::new(&details_args(&shell, &tile));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        details.now.set(NOW_MS);
        window.frame(Duration::from_millis(16));
        assert_eq!(details.status_row.title.get(), "Connected");
        assert_eq!(details.status_row.subtitle.get(), "example.org");
        assert!(details.status_row.highlighted.get());
        assert_eq!(details.refresh_button.icon.get(), "sync");
        assert_eq!(details.refresh_button.label.get(), "Refresh");
        assert!(!details.login_row.item.visible.get());
        assert!(details.section.visible.get());
        assert_eq!(details.section.text.get(), "Devices");
        assert!(!details.empty_text.visible.get());
        // This device first, then online before offline (tailscaleStatus.summary); "last seen" from the P0 clock:
        // the server was seen at 2026-12-20T10:00:00Z, 3 days and 2 hours before.
        assert_eq!(
            rows(&details),
            vec![
                "laptop (this device), 100.64.0.1 · linux · online",
                "phone, 100.64.0.2 · android · online",
                "server, 100.64.0.3 · linux · last seen 3d ago",
            ]
        );
        let status = tailscale.state.get();
        let server = status
            .peers
            .iter()
            .find(|peer| peer.hostname == "server")
            .unwrap();
        assert_eq!(last_seen(server, NOW_MS), "last seen 3d ago");
        let mut recent = server.clone();
        recent.last_seen = "2026-12-23T11:55:00Z".to_owned();
        assert_eq!(
            subtitle_of(&recent, NOW_MS),
            "100.64.0.3 · linux · last seen 5m ago"
        );
        recent.last_seen = "2026-12-23T09:00:00Z".to_owned();
        assert_eq!(last_seen(&recent, NOW_MS), "last seen 3h ago");
        recent.last_seen = String::new();
        assert_eq!(subtitle_of(&recent, NOW_MS), "100.64.0.3 · linux · offline");
        recent.ip.clear();
        recent.os.clear();
        assert_eq!(subtitle_of(&recent, NOW_MS), "offline");
        assert!(is_phone("iOS") && is_phone("android") && !is_phone("linux"));
        // The list follows the tailnet: stopped, only this device is left.
        tailscale.raw.set(Some(serde_json::json!({
            "BackendState": "Stopped",
            "Self": { "ID": "n1", "HostName": "laptop", "Online": false },
            "Peer": null
        })));
        window.frame(Duration::from_millis(32));
        assert_eq!(rows(&details), vec!["laptop (this device), offline"]);
        assert!(!details.error_text.visible.get());
        tailscale.last_error.set("not the operator".to_owned());
        assert!(details.error_text.visible.get());
    }

    #[test]
    fn logged_out_and_the_login_row() {
        let event_loop = event_loop();
        let (shell, dir, tile) = setup("tailscale-details-login", "needs-login.json", false);
        let tailscale = shell.tailscale_state();
        run_until(&event_loop, "the status", || tailscale.needs_login.get());
        let details = TailscaleDetails::new(&details_args(&shell, &tile));
        assert_eq!(details.status_row.title.get(), "Logged out");
        assert_eq!(details.status_row.subtitle.get(), "");
        assert!(details.login_row.item.visible.get());
        assert_eq!(details.login_row.title.get(), "Log in");
        assert!(details.login_row.clickable.get());
        // Only this device: the list shows it alone.
        assert_eq!(details.peers.get().len(), 1);
        tailscale.action.set("login".to_owned());
        assert_eq!(
            details.status_row.subtitle.get(),
            "Waiting for the login in the browser"
        );
        tailscale.action.set(String::new());
        // The login row's tap logs in through the tile's run (`tailscale login --timeout=300s`).
        details.login_row.clicked.emit(());
        run_until(&event_loop, "the login", || {
            program_log(&dir, "tailscale").contains(&"login --timeout=300s".to_owned())
        });
        run_until(&event_loop, "connected", || tailscale.connected.get());
        assert!(!details.login_row.item.visible.get());
        // A waiting login's page: the row offers to open it again (not tapped here: it would start a browser).
        tailscale
            .auth_url
            .set("https://login.example.org/a/0".to_owned());
        assert!(details.login_row.item.visible.get());
        assert_eq!(details.login_row.title.get(), "Open the login page");
        assert_eq!(
            details.login_row.subtitle.get(),
            "https://login.example.org/a/0"
        );
    }

    #[test]
    fn no_peers_refresh_and_the_dry_run() {
        let event_loop = event_loop();
        let (shell, dir, tile) = setup("tailscale-details-dry", "stopped.json", true);
        let tailscale = shell.tailscale_state();
        run_until(&event_loop, "the status", || tailscale.available.get());
        let details = TailscaleDetails::new(&details_args(&shell, &tile));
        assert_eq!(details.status_row.title.get(), "Disconnected");
        // The stopped status still names this device.
        assert_eq!(details.peers.get().len(), 1);
        tailscale.raw.set(Some(
            serde_json::json!({ "BackendState": "Stopped", "Peer": null }),
        ));
        assert!(details.empty_text.visible.get());
        assert_eq!(details.empty_text.text.get(), "No peers found");
        assert!(!details.section.visible.get());
        assert!(!details.list.visible.get());
        // Refresh reads the status again.
        let reads = |log: &[String]| log.iter().filter(|line| line.starts_with("status")).count();
        let before = reads(&program_log(&dir, "tailscale"));
        details.refresh_button.clicked.emit(());
        run_until(&event_loop, "a read", || {
            reads(&program_log(&dir, "tailscale")) > before
        });
        // In a dry run with tailscale itself (no stand-in) the login is only logged.
        tile.stand_in.set(false);
        tailscale
            .raw
            .set(Some(serde_json::json!({ "BackendState": "NeedsLogin" })));
        details.login_row.clicked.emit(());
        run_for(&event_loop, Duration::from_millis(300));
        assert!(
            !program_log(&dir, "tailscale")
                .iter()
                .any(|line| line.starts_with("login"))
        );
    }
}
