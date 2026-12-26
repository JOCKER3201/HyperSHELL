// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/VpnDetails.qml
// See LICENSES/Apache-2.0.txt.
//
// The VPN tile's details (DankMaterialShell's VpnDetailContent and the profile actions of VpnWidget): every
// NetworkManager VPN profile (Core/VpnConnections) as a row of the shade's details list, lit while it is up (as the
// Wi-Fi list lights the connected network); a tap brings it up or takes it down, through the tile's run() (the dry run
// only logs).
//
// PORT: the Loader is made at once (QsDetailsHost gives the tile and the profile with `DetailsArgs`); `toggleProfile`
// takes the profile's uuid. The ListView's model follows `profiles` by uuid; `acceptedButtons: Qt.NoButton` is a
// flickable that only fingers drag (a mouse scrolls it with the wheel).
//
// Owner: p2-tiles-network.

use std::rc::{Rc, Weak};

use hyper_shell_logic::core::nmcli_output::VpnProfile;
use hypertk::input::DeviceSet;
use hypertk::model::model_from_prop;
use hypertk::text::Wrap;
use hypertk::{BoundsBehavior, Column, Delegate, HAlign, Item, ListView, Memo, Prop, Text, VAlign};

use crate::core::vpn_connections::VpnConnections;
use crate::shade::tiles::hotspot_details::details_row::{DetailsRow, row_height};
use crate::shade::tiles::qs_tile_def::{DetailsArgs, DetailsFactory, TileDetailsView};
use crate::widgets::icon;

/// VpnDetails.qml: the tile's details under QsDetailsHost's title row.
pub struct VpnDetails {
    pub item: Item,
    /// `tile`, `profile`, `maxListHeight`.
    pub args: DetailsArgs,
    vpn: Rc<VpnConnections>,
    /// `profiles`: the list's rows (the model follows this prop by a weak subscription, so the view keeps it).
    #[allow(
        dead_code,
        reason = "kept so that the list's model keeps following the profiles"
    )]
    profiles: Prop<Vec<VpnProfile>>,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    column: Column,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    empty_text: Text,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    list: ListView<VpnProfile>,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    error_text: Text,
}

impl VpnDetails {
    pub fn new(args: &DetailsArgs) -> Rc<VpnDetails> {
        let shell = args.shell.clone();
        let profile = args.profile.clone();
        let theme = shell.theme.clone();
        let vpn = shell.vpn_connections();
        let dp = {
            let profile = profile.clone();
            move |value: f64| profile.dp(value)
        };
        let rows = row_height(&profile);
        // `profiles`.
        let profiles = {
            let vpn = vpn.clone();
            Prop::bound(move || vpn.profiles.get())
        };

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

        // "No VPN profiles".
        let empty_text = icon::text(&shell);
        column.add_child(&empty_text);
        {
            let width = column.width.clone();
            empty_text.width.bind(move || width.get());
        }
        {
            let rows = rows.clone();
            empty_text.height.bind(move || rows.get() as f32);
        }
        {
            let profiles = profiles.clone();
            empty_text
                .visible
                .bind(move || profiles.with(Vec::is_empty));
        }
        empty_text.vertical_alignment.set(VAlign::Center);
        empty_text.horizontal_alignment.set(HAlign::Center);
        empty_text.text.set("No VPN profiles".to_owned());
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

        Rc::new_cyclic(|this: &Weak<VpnDetails>| {
            let list_width: Prop<f32> = Prop::new(0.0);
            let count = {
                let profiles = profiles.clone();
                Memo::new(move || profiles.with(Vec::len))
            };
            let list = {
                let (shell, profile, rows, vpn, this, list_width) = (
                    shell.clone(),
                    profile.clone(),
                    rows.clone(),
                    vpn.clone(),
                    this.clone(),
                    list_width.clone(),
                );
                ListView::new(move |delegate: &Delegate<VpnProfile>| {
                    let row = DetailsRow::new(&shell, &profile, &rows);
                    {
                        let list_width = list_width.clone();
                        row.item.width.bind(move || list_width.get());
                    }
                    {
                        let index = delegate.index.clone();
                        row.first.bind(move || index.get() == 0);
                    }
                    {
                        let (index, count) = (delegate.index.clone(), count.clone());
                        row.last.bind(move || index.get() + 1 == count.get());
                    }
                    {
                        let data = delegate.data.clone();
                        row.highlighted
                            .bind(move || data.with(|entry| entry.active));
                    }
                    {
                        let data = delegate.data.clone();
                        row.icon.bind(move || {
                            if data.with(|entry| entry.active) {
                                "vpn_lock"
                            } else {
                                "vpn_key"
                            }
                            .to_owned()
                        });
                    }
                    {
                        let data = delegate.data.clone();
                        row.title
                            .bind(move || data.with(|entry| entry.name.clone()));
                    }
                    {
                        let (data, vpn) = (delegate.data.clone(), vpn.clone());
                        row.subtitle
                            .bind(move || data.with(|entry| status_of(&vpn, entry)));
                    }
                    {
                        let (data, this) = (delegate.data.clone(), this.clone());
                        row.clicked
                            .connect(move |_| {
                                if let Some(details) = this.upgrade() {
                                    details.toggle_profile(&data.get_untracked().uuid);
                                }
                            })
                            .detach();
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
                let (content, max) = (
                    list.flickable.content_height.clone(),
                    args.max_list_height.clone(),
                );
                list.height
                    .bind(move || content.get().min(max.get() as f32));
            }
            {
                let profiles = profiles.clone();
                list.visible
                    .bind(move || profiles.with(|profiles| !profiles.is_empty()));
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
                .set(Some(model_from_prop(&profiles, |entry: &VpnProfile| {
                    entry.uuid.clone()
                })));

            // The last error.
            let error_text = icon::text(&shell);
            column.add_child(&error_text);
            {
                let width = column.width.clone();
                error_text.width.bind(move || width.get());
            }
            {
                let vpn = vpn.clone();
                error_text
                    .visible
                    .bind(move || vpn.last_error.with(|error| !error.is_empty()));
            }
            error_text.wrap_mode.set(Wrap::WordOrAnywhere);
            {
                let vpn = vpn.clone();
                error_text.text.bind(move || vpn.last_error.get());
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

            VpnDetails {
                item,
                args: args.clone(),
                vpn,
                profiles: profiles.clone(),
                column,
                empty_text,
                list,
                error_text,
            }
        })
    }

    /// `toggleProfile(entry)`: through the tile's `run`.
    pub fn toggle_profile(&self, uuid: &str) {
        let Some(entry) = self.vpn.profile(uuid) else {
            return;
        };
        let verb = if entry.active
            || entry.activating
            || self.vpn.pending_uuid.get_untracked() == entry.uuid
        {
            "disconnect"
        } else {
            "connect"
        };
        let vpn = self.vpn.clone();
        self.args.tile.run(
            &format!("{verb} the VPN profile {}", entry.name),
            move || {
                vpn.toggle_profile(&entry.uuid);
            },
        );
    }
}

/// `statusOf(entry)`: tracked (the delegates' subtitles bind it).
fn status_of(vpn: &VpnConnections, entry: &VpnProfile) -> String {
    let kind = if entry.kind == "wireguard" {
        "WireGuard"
    } else {
        "VPN"
    };
    if vpn.stopping.with(|stopping| stopping.contains(&entry.uuid)) {
        return "Disconnecting…".to_owned();
    }
    if entry.activating || vpn.pending_uuid.with(|pending| *pending == entry.uuid) {
        return "Connecting…".to_owned();
    }
    if entry.active {
        format!("{kind}, connected")
    } else {
        kind.to_owned()
    }
}

impl TileDetailsView for VpnDetails {
    fn item(&self) -> &Item {
        &self.item
    }
}

/// The tile's `details` factory.
pub fn factory() -> DetailsFactory {
    Rc::new(|args: &DetailsArgs| VpnDetails::new(args) as Rc<dyn TileDetailsView>)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{Button, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::Shell;
    use crate::shade::tiles::internet_tile::test_support::{
        OFFICE_VPN, WG_HOME, details_args, event_loop, fixture_nmcli, headless_with, program_log,
        run_for, run_until, test_dir,
    };
    use crate::shade::tiles::qs_tile_def::QsTileDef;
    use crate::shade::tiles::vpn_tile;

    fn setup(name: &str, dry_run: bool) -> (Shell, std::path::PathBuf, Rc<QsTileDef>) {
        let dir = test_dir(name);
        let nmcli = fixture_nmcli(&dir);
        let shell = headless_with(|hooks| {
            hooks.nmcli = Some(nmcli.clone());
            hooks.dev_dryrun = dry_run;
        });
        let tile = vpn_tile::new(&shell, "vpn");
        (shell, dir, tile)
    }

    /// The accessible names of the list's realised rows ("title, subtitle").
    fn rows(details: &VpnDetails) -> Vec<String> {
        (0..details.list.count.get())
            .filter_map(|index| details.list.item_at_index(index))
            .map(|item| item.accessible().name.get())
            .collect()
    }

    #[test]
    fn rows_follow_the_profiles() {
        let event_loop = event_loop();
        let (shell, dir, tile) = setup("vpn-details", false);
        let vpn = shell.vpn_connections();
        run_until(&event_loop, "the profiles", || {
            vpn.profiles.get().len() == 2
        });
        let window = HeadlessWindow::new(Size::new(400.0, 600.0));
        let details = VpnDetails::new(&details_args(&shell, &tile));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        window.frame(Duration::from_millis(16));
        assert!(!details.empty_text.visible.get());
        assert!(details.list.visible.get());
        assert_eq!(details.list.count.get(), 2);
        // VpnDetails.qml's statusOf: the kind, and ", connected" while up.
        assert_eq!(
            rows(&details),
            vec!["Office: VPN, VPN", "wg-home, WireGuard"]
        );
        // Two rows of 48 dp with dp(2) between: the list as tall as its content.
        assert_eq!(details.list.height.get(), 48.0 + 2.0 + 48.0);
        assert!(!details.list.flickable.interactive.get());
        assert!(!details.error_text.visible.get());

        // wg-home up.
        std::fs::copy(
            dir.join(format!("up-{WG_HOME}.txt")),
            dir.join("connections.txt"),
        )
        .unwrap();
        vpn.refresh();
        run_until(&event_loop, "wg-home up", || vpn.connected.get());
        window.frame(Duration::from_millis(32));
        assert_eq!(
            rows(&details),
            vec!["Office: VPN, VPN", "wg-home, WireGuard, connected"]
        );
        let wg = vpn.profile(WG_HOME).unwrap();
        let office = vpn.profile(OFFICE_VPN).unwrap();
        // Pending and stopping.
        vpn.pending_uuid.set(OFFICE_VPN.to_owned());
        assert_eq!(status_of(&vpn, &office), "Connecting…");
        vpn.stopping.set(vec![WG_HOME.to_owned()]);
        assert_eq!(status_of(&vpn, &wg), "Disconnecting…");
        vpn.pending_uuid.set(String::new());
        vpn.stopping.set(Vec::new());
        // An error shows under the list.
        vpn.last_error.set("no secrets".to_owned());
        assert!(details.error_text.visible.get());
        assert_eq!(details.error_text.text.get(), "no secrets");
    }

    #[test]
    fn a_tap_toggles_the_profile() {
        let event_loop = event_loop();
        let (shell, dir, tile) = setup("vpn-details-tap", false);
        let vpn = shell.vpn_connections();
        run_until(&event_loop, "the profiles", || {
            vpn.profiles.get().len() == 2
        });
        let window = HeadlessWindow::new(Size::new(400.0, 600.0));
        let details = VpnDetails::new(&details_args(&shell, &tile));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        window.frame(Duration::from_millis(16));
        // A click on the second row (wg-home): `nmcli connection up uuid <uuid>`.
        let row = details.list.item_at_index(1).expect("the second row");
        let centre = row.map_to_item(Point::new(200.0, 24.0), None);
        window.mouse(
            MotionAction::Down,
            Button::Primary,
            centre,
            Duration::from_millis(100),
        );
        window.mouse(
            MotionAction::Up,
            Button::Primary,
            centre,
            Duration::from_millis(150),
        );
        run_until(&event_loop, "wg-home up", || {
            vpn.connected.get() && vpn.pending_uuid.get().is_empty()
        });
        assert!(program_log(&dir, "nmcli").contains(&format!("connection up uuid {WG_HOME}")));
        // Up: the same row takes it down.
        details.toggle_profile(WG_HOME);
        run_until(&event_loop, "wg-home down", || {
            !vpn.connected.get() && !vpn.busy.get()
        });
        assert!(program_log(&dir, "nmcli").contains(&format!("connection down uuid {WG_HOME}")));
    }

    #[test]
    fn no_profiles_and_the_dry_run() {
        let event_loop = event_loop();
        let (shell, dir, tile) = setup("vpn-details-dry", true);
        let listing: String = std::fs::read_to_string(dir.join("connections.txt"))
            .unwrap()
            .lines()
            .filter(|line| !line.contains(":vpn:") && !line.contains(":wireguard:"))
            .map(|line| format!("{line}\n"))
            .collect();
        std::fs::write(dir.join("connections.txt"), listing).unwrap();
        let nm = shell.nm_connections();
        let vpn = shell.vpn_connections();
        vpn.refresh();
        // The listing read again after the one the tile started (which may still show the profiles).
        run_until(&event_loop, "the listing without VPN", || {
            nm.known.get() && vpn.profiles.get().is_empty()
        });
        let details = VpnDetails::new(&details_args(&shell, &tile));
        assert!(details.empty_text.visible.get());
        assert_eq!(details.empty_text.text.get(), "No VPN profiles");
        assert!(!details.list.visible.get());

        std::fs::copy(
            dir.join(format!("down-{WG_HOME}.txt")),
            dir.join("connections.txt"),
        )
        .unwrap();
        vpn.refresh();
        run_until(&event_loop, "the profiles", || {
            vpn.profiles.get().len() == 2
        });
        assert!(!details.empty_text.visible.get());
        // nmcli itself is held back in a dry run.
        tile.stand_in.set(false);
        details.toggle_profile(WG_HOME);
        run_for(&event_loop, Duration::from_millis(300));
        assert!(
            !program_log(&dir, "nmcli")
                .iter()
                .any(|line| line.starts_with("connection up"))
        );
        assert!(vpn.pending_uuid.get().is_empty());
    }
}
