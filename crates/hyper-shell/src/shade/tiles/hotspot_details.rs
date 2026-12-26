// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/HotspotDetails.qml
// See LICENSES/Apache-2.0.txt.
//
// The Hotspot tile's details (Android's hotspot settings as DankMaterialShell's hotspot configuration offers them in its
// control center: the network's name and passphrase): the hotspot's state, its name and its passphrase (hidden unless
// shown), saved with the check button. The fields are filled from the profile when the details open (its secrets read
// by Core/Hotspot's `loadSecrets`); saving goes through the tile's run() (the dry run only logs), and restarts a hotspot
// that is on, so that it takes the new name and passphrase (Core/Hotspot). WPA2 needs 8 to 63 printable ASCII
// characters; a name 1 to 32 bytes in UTF-8 (SoftApConfiguration's limits; a letter with a diacritic takes two). The
// on-screen keyboard types into the fields as into the Wi-Fi password (Core/KeyboardState).
//
// PORT: the Loader is made at once (QsDetailsHost gives the tile and the profile with `DetailsArgs`). The passphrase is
// in the password field only while the view shows: it comes from `loadSecrets` as a `Secret`, is copied into the field,
// leaves it as a `Secret` (`save`), and the field is emptied and blurred when the view goes (`Drop`). The show/hide
// toggle is the QML's `showPassword.shown`.
//
// Owner: p2-tiles-network.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::nmcli_output::{valid_password, valid_ssid};
use hypertk::text::Wrap;
use hypertk::{Column, Item, Prop, Text};

use crate::core::hotspot::{Hotspot, HotspotSecrets};
use crate::services::agents::Secret;
use crate::shade::tiles::qs_tile_def::{DetailsArgs, DetailsFactory, TileDetailsView};
use crate::widgets::icon;
use crate::widgets::round_icon_button::RoundIconButton;

pub(crate) mod details_row;
mod field;

use details_row::{DetailsRow, row_height};
use field::Field;

/// "Saved": what a successful save says.
const SAVED: &str = "Saved";
/// What a save that restarts the hotspot says until it is done.
const RESTARTING: &str = "Restarting the hotspot…";

/// HotspotDetails.qml: the tile's details under QsDetailsHost's title row.
pub struct HotspotDetails {
    pub item: Item,
    /// `tile`, `profile`, `maxListHeight`.
    pub args: DetailsArgs,
    /// `message`: what the last save said.
    pub message: Prop<String>,
    /// `loaded`: the passphrase was read.
    pub loaded: Prop<bool>,
    hotspot: Rc<Hotspot>,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    column: Column,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    state_row: Rc<DetailsRow>,
    name_field: Rc<Field>,
    password_field: Rc<Field>,
    /// `showPassword.shown`.
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    shown: Prop<bool>,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    show_password: Rc<RoundIconButton>,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    save_button: Rc<RoundIconButton>,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    message_text: Text,
    /// The view has gone: a late `loadSecrets` answer fills nothing.
    gone: Rc<Cell<bool>>,
}

impl HotspotDetails {
    pub fn new(args: &DetailsArgs) -> Rc<HotspotDetails> {
        let shell = args.shell.clone();
        let profile = args.profile.clone();
        let tile = args.tile.clone();
        let theme = shell.theme.clone();
        let hotspot = shell.hotspot();
        let dp = {
            let profile = profile.clone();
            move |value: f64| profile.dp(value)
        };
        let rows = row_height(&profile);
        let message = Prop::new(String::new());
        let loaded = Prop::new(false);
        let shown = Prop::new(false);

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

        // The hotspot's state.
        let state_row = DetailsRow::new(&shell, &profile, &rows);
        column.add_child(&state_row.item);
        full_width(&state_row.item);
        state_row.clickable.set(false);
        {
            let tile = tile.clone();
            state_row.highlighted.bind(move || tile.active.get());
        }
        {
            let tile = tile.clone();
            state_row.icon.bind(move || tile.icon.get());
        }
        {
            let tile = tile.clone();
            state_row.title.bind(move || tile.secondary.get());
        }
        {
            let hotspot = hotspot.clone();
            state_row.subtitle.bind(move || {
                if !hotspot.wifi_on.get() {
                    "Turn on Wi-Fi to share the connection".to_owned()
                } else if hotspot.configured.get() {
                    hotspot.ssid.get()
                } else {
                    "Not set up yet: a name and a password are made when it is turned on".to_owned()
                }
            });
        }

        let screen = profile.screen.name.clone();
        let name_field = Field::new(&shell, &profile, format!("hotspot-name:{screen}"));
        column.add_child(&name_field.item);
        full_width(&name_field.item);
        name_field.placeholder.set("Hotspot name".to_owned());

        // The passphrase and the two buttons.
        let password_row = Item::new();
        column.add_child(&password_row);
        full_width(&password_row);
        let password_field = Field::new(&shell, &profile, format!("hotspot-password:{screen}"));
        password_row.add_child(&password_field.item);
        {
            let height = password_field.item.height.clone();
            password_row.height.bind(move || height.get());
        }
        password_field
            .placeholder
            .set("Hotspot password".to_owned());
        {
            let shown = shown.clone();
            password_field.password.bind(move || !shown.get());
        }
        let buttons = hypertk::Row::new();
        password_row.add_child(&buttons);
        buttons.anchors().right(Some(password_row.right()));
        buttons
            .anchors()
            .vertical_center(Some(password_row.vertical_center()));
        {
            let dp = dp.clone();
            buttons.spacing.bind(move || dp(4.0) as f32);
        }
        password_field
            .item
            .anchors()
            .left(Some(password_row.left()));
        password_field.item.anchors().right(Some(buttons.left()));
        {
            let dp = dp.clone();
            password_field
                .item
                .anchors()
                .right_margin
                .bind(move || dp(8.0) as f32);
        }

        let show_password = RoundIconButton::new(&shell, profile.clone());
        buttons.add_child(&show_password.item);
        {
            let shown = shown.clone();
            show_password.icon.bind(move || {
                if shown.get() {
                    "visibility_off"
                } else {
                    "visibility"
                }
                .to_owned()
            });
        }
        {
            let shown = shown.clone();
            show_password.label.bind(move || {
                if shown.get() {
                    "Hide password"
                } else {
                    "Show password"
                }
                .to_owned()
            });
        }
        let save_button = RoundIconButton::new(&shell, profile.clone());
        buttons.add_child(&save_button.item);
        save_button.icon.set("check".to_owned());
        save_button.label.set("Save".to_owned());
        save_button.filled_button.set(true);

        // What the last save said, else the hotspot's last error.
        let message_text = icon::text(&shell);
        column.add_child(&message_text);
        full_width(&message_text);
        message_text.wrap_mode.set(Wrap::WordOrAnywhere);
        {
            let (message, hotspot) = (message.clone(), hotspot.clone());
            message_text.text.bind(move || {
                let said = message.get();
                if said.is_empty() {
                    hotspot.last_error.get()
                } else {
                    said
                }
            });
        }
        {
            let text = message_text.text.clone();
            message_text
                .visible
                .bind(move || text.with(|text| !text.is_empty()));
        }
        {
            let (message, theme) = (message.clone(), theme.clone());
            message_text.color.bind(move || {
                let said = message.get();
                if said == SAVED || said == RESTARTING {
                    theme.surface_variant_text.get()
                } else {
                    theme.error.get()
                }
            });
        }
        {
            let dp = dp.clone();
            message_text
                .font_size
                .bind(move || icon::pixel_size(dp(13.0)));
        }

        let details = Rc::new_cyclic(|this: &Weak<HotspotDetails>| {
            let save = {
                let this = this.clone();
                move || {
                    if let Some(details) = this.upgrade() {
                        details.save_fields();
                    }
                }
            };
            {
                let save = save.clone();
                save_button.clicked.connect(move |_| save()).detach();
            }
            password_field.accepted.connect(move |_| save()).detach();
            {
                let password = Rc::downgrade(&password_field);
                name_field
                    .accepted
                    .connect(move |_| {
                        if let Some(password) = password.upgrade() {
                            password.focus_field();
                        }
                    })
                    .detach();
            }
            {
                let shown = shown.clone();
                show_password
                    .clicked
                    .connect(move |_| shown.set(!shown.get_untracked()))
                    .detach();
            }
            HotspotDetails {
                item,
                args: args.clone(),
                message,
                loaded,
                hotspot,
                column,
                state_row,
                name_field,
                password_field,
                shown,
                show_password,
                save_button,
                message_text,
                gone: Rc::new(Cell::new(false)),
            }
        });

        // `Component.onCompleted`: the fields from the profile.
        {
            let this = Rc::downgrade(&details);
            let gone = details.gone.clone();
            details
                .hotspot
                .load_secrets(Box::new(move |secrets: HotspotSecrets| {
                    if gone.get() {
                        return;
                    }
                    let Some(details) = this.upgrade() else {
                        return;
                    };
                    let ssid = if secrets.ssid.is_empty() {
                        details.hotspot.ssid.get_untracked()
                    } else {
                        secrets.ssid.clone()
                    };
                    details.name_field.input.text.set(ssid);
                    details
                        .password_field
                        .input
                        .text
                        .set(secrets.password.expose().to_owned());
                    details.loaded.set(true);
                }));
        }
        details
    }

    /// The check button and the passphrase's Enter: `save(nameField.text, passwordField.text)`.
    fn save_fields(&self) {
        let ssid = self.name_field.input.text.get_untracked();
        let password = self
            .password_field
            .input
            .text
            .with(|text| Secret::copy_from(text));
        self.save(&ssid, password);
    }

    /// `save(ssid, password)`: through the tile's `run`, `Hotspot::configure`.
    pub fn save(&self, ssid: &str, password: Secret) {
        if !valid_ssid(ssid) {
            self.message.set(
                if ssid.is_empty() {
                    "Enter a name"
                } else {
                    "Enter a shorter name (at most 32 bytes)"
                }
                .to_owned(),
            );
            return;
        }
        if !valid_password(password.expose()) {
            self.message
                .set("The password needs 8 to 63 characters, without accented letters".to_owned());
            return;
        }
        let restarting =
            self.hotspot.enabled.get_untracked() || self.hotspot.activating.get_untracked();
        self.message.set(String::new());
        let hotspot = self.hotspot.clone();
        let message = self.message.downgrade();
        let ran = self
            .args
            .tile
            .run(&format!("set up the hotspot as {ssid}"), {
                let hotspot = hotspot.clone();
                move || {
                    let done = {
                        let hotspot = hotspot.clone();
                        move |ok: bool| {
                            if let Some(message) = message.upgrade() {
                                message.set(if ok {
                                    SAVED.to_owned()
                                } else {
                                    hotspot.last_error.get_untracked()
                                });
                            }
                        }
                    };
                    hotspot.configure(ssid, password, Some(Box::new(done)));
                }
            });
        if ran && restarting && self.message.with(String::is_empty) {
            self.message.set(RESTARTING.to_owned());
        }
    }
}

impl Drop for HotspotDetails {
    fn drop(&mut self) {
        // `Component.onDestruction` of both fields, and the passphrase gone with the view.
        self.gone.set(true);
        self.name_field.blur();
        self.password_field.blur();
        self.password_field.input.text.set(String::new());
    }
}

impl TileDetailsView for HotspotDetails {
    fn item(&self) -> &Item {
        &self.item
    }
}

/// The tile's `details` factory.
pub fn factory() -> DetailsFactory {
    Rc::new(|args: &DetailsArgs| HotspotDetails::new(args) as Rc<dyn TileDetailsView>)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::EchoMode;
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::Shell;
    use crate::shade::tiles::hotspot_tile;
    use crate::shade::tiles::internet_tile::test_support::{
        HOTSPOT, details_args, event_loop, fixture_nmcli, headless_with, program_log, run_for,
        run_until, test_dir, wifi_device,
    };

    /// A made-up passphrase (never a real one): it must reach neither the log nor the fixture's argument lines.
    const PASSPHRASE: &str = "correct-horse-42";

    fn setup(
        name: &str,
        dry_run: bool,
    ) -> (
        Shell,
        std::path::PathBuf,
        Rc<crate::shade::tiles::qs_tile_def::QsTileDef>,
    ) {
        let dir = test_dir(name);
        let nmcli = fixture_nmcli(&dir);
        let shell = headless_with(|hooks| {
            hooks.nmcli = Some(nmcli.clone());
            hooks.dev_dryrun = dry_run;
        });
        shell
            .services
            .network
            .devices
            .set(vec![wifi_device(vec![])]);
        shell.services.network.wifi_enabled.set(true);
        let tile = hotspot_tile::new(&shell, "hotspot");
        (shell, dir, tile)
    }

    #[test]
    fn fields_come_from_the_profile_and_the_state_row_follows_the_tile() {
        let event_loop = event_loop();
        let (shell, _dir, tile) = setup("hotspot-details", false);
        let hotspot = shell.hotspot();
        run_until(&event_loop, "the profile", || hotspot.configured.get());
        let window = HeadlessWindow::new(Size::new(400.0, 600.0));
        let details = HotspotDetails::new(&details_args(&shell, &tile));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        // loadSecrets: the name and the passphrase of `nmcli -s ... connection show uuid <uuid>`.
        run_until(&event_loop, "the secrets", || details.loaded.get());
        assert_eq!(details.name_field.input.text.get(), "Hotspot_1234");
        assert_eq!(details.password_field.input.text.get(), "made-up-pass");
        // The state row: the tile's state over the hotspot's name.
        assert_eq!(details.state_row.title.get(), "Off");
        assert_eq!(details.state_row.icon.get(), "wifi_tethering_off");
        assert_eq!(details.state_row.subtitle.get(), "Hotspot_1234");
        assert!(!details.state_row.highlighted.get());
        assert!(!details.state_row.clickable.get());
        shell.services.network.wifi_enabled.set(false);
        assert_eq!(
            details.state_row.subtitle.get(),
            "Turn on Wi-Fi to share the connection"
        );
        shell.services.network.wifi_enabled.set(true);
        // Without a profile.
        hotspot.profile.set(None);
        assert_eq!(
            details.state_row.subtitle.get(),
            "Not set up yet: a name and a password are made when it is turned on"
        );
        // The rows, the fields and the buttons (HotspotDetails.qml's sizes at 1 px/dp, pointer first).
        assert_eq!(details.state_row.item.height.get(), 48.0);
        assert_eq!(details.name_field.item.height.get(), 40.0);
        assert_eq!(details.name_field.placeholder.get(), "Hotspot name");
        assert_eq!(details.password_field.placeholder.get(), "Hotspot password");
        assert_eq!(details.name_field.field_id, "hotspot-name:HEADLESS-1");
        assert_eq!(
            details.password_field.field_id,
            "hotspot-password:HEADLESS-1"
        );
        assert!(
            details.name_field.placeholder_text().visible.get()
                == details.name_field.input.text.get().is_empty()
        );
        assert_eq!(details.save_button.icon.get(), "check");
        assert_eq!(details.save_button.label.get(), "Save");
        assert!(details.save_button.filled_button.get());
        // Column: row, name, password row, spacing dp(8); the message hidden while there is none.
        window.frame(Duration::from_millis(16));
        assert!(!details.message_text.visible.get());
        assert_eq!(details.name_field.item.y.get(), 48.0 + 8.0);
        assert_eq!(
            details.item.implicit_height.get(),
            48.0 + 8.0 + 40.0 + 8.0 + 40.0
        );
        // The password field ends dp(8) before the buttons (two of 40 dp with dp(4) between).
        assert_eq!(details.password_field.item.width.get(), 400.0 - 8.0 - 84.0);
    }

    #[test]
    fn show_password_and_the_keyboard() {
        let event_loop = event_loop();
        let (shell, _dir, tile) = setup("hotspot-details-keyboard", false);
        let hotspot = shell.hotspot();
        run_until(&event_loop, "the profile", || hotspot.configured.get());
        let window = HeadlessWindow::new(Size::new(400.0, 600.0));
        let details = HotspotDetails::new(&details_args(&shell, &tile));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        run_until(&event_loop, "the secrets", || details.loaded.get());
        assert_eq!(
            details.password_field.input.echo_mode.get(),
            EchoMode::Password
        );
        assert_eq!(details.show_password.icon.get(), "visibility");
        assert_eq!(details.show_password.label.get(), "Show password");
        details.show_password.clicked.emit(());
        assert_eq!(
            details.password_field.input.echo_mode.get(),
            EchoMode::Normal
        );
        assert_eq!(details.show_password.icon.get(), "visibility_off");
        assert_eq!(details.show_password.label.get(), "Hide password");
        assert_eq!(details.name_field.input.echo_mode.get(), EchoMode::Normal);
        details.show_password.clicked.emit(());

        // A field with the focus is announced to the on-screen keyboard (a password as a password).
        details.name_field.focus_field();
        let theme = shell.theme.clone();
        assert_eq!(details.name_field.border(), (2.0, theme.primary.get()));
        assert_eq!(details.password_field.border(), (1.0, theme.outline.get()));
        let field = shell
            .keyboard_state
            .shell_field
            .get()
            .expect("an announced field");
        assert_eq!(
            (
                field.id.as_str(),
                field.purpose.as_str(),
                field.screen.as_str()
            ),
            ("hotspot-name:HEADLESS-1", "normal", "HEADLESS-1")
        );
        (field.callbacks.insert)("!");
        assert_eq!(details.name_field.input.text.get(), "Hotspot_1234!");
        (field.callbacks.backspace)();
        assert_eq!(details.name_field.input.text.get(), "Hotspot_1234");
        // Enter in the name moves to the passphrase.
        (field.callbacks.enter)();
        let field = shell
            .keyboard_state
            .shell_field
            .get()
            .expect("the passphrase announced");
        assert_eq!(
            (field.id.as_str(), field.purpose.as_str()),
            ("hotspot-password:HEADLESS-1", "password")
        );

        // The view goes: the field is blurred and the passphrase dropped.
        assert_eq!(details.password_field.input.text.get(), "made-up-pass");
        let password = details.password_field.input.text.clone();
        drop(details);
        assert!(shell.keyboard_state.shell_field.get().is_none());
        assert_eq!(password.get(), "");
    }

    #[test]
    fn save_checks_the_values() {
        let event_loop = event_loop();
        let (shell, dir, tile) = setup("hotspot-details-checks", false);
        let theme = shell.theme.clone();
        let details = HotspotDetails::new(&details_args(&shell, &tile));
        details.save("", Secret::copy_from(PASSPHRASE));
        assert_eq!(details.message.get(), "Enter a name");
        assert_eq!(details.message_text.color.get(), theme.error.get());
        assert!(details.message_text.visible.get());
        // 33 bytes: 31 letters and a "ż" (two bytes in UTF-8).
        details.save(
            &format!("{}ż", "a".repeat(31)),
            Secret::copy_from(PASSPHRASE),
        );
        assert_eq!(
            details.message.get(),
            "Enter a shorter name (at most 32 bytes)"
        );
        details.save("MyHotspot", Secret::copy_from("short"));
        assert_eq!(
            details.message.get(),
            "The password needs 8 to 63 characters, without accented letters"
        );
        details.save("MyHotspot", Secret::copy_from("zażółć gęślą"));
        assert_eq!(
            details.message.get(),
            "The password needs 8 to 63 characters, without accented letters"
        );
        run_for(&event_loop, Duration::from_millis(200));
        assert!(
            !program_log(&dir, "nmcli")
                .iter()
                .any(|line| line.contains("modify"))
        );
    }

    #[test]
    fn save_renames_secures_and_restarts() {
        let event_loop = event_loop();
        let (shell, dir, tile) = setup("hotspot-details-save", false);
        let theme = shell.theme.clone();
        let hotspot = shell.hotspot();
        run_until(&event_loop, "the profile", || hotspot.configured.get());
        let details = HotspotDetails::new(&details_args(&shell, &tile));
        // Off: renamed (`nmcli connection modify uuid U 802-11-wireless.ssid S`), then the passphrase through the
        // editor's stdin (`nmcli connection edit uuid U`), then "Saved".
        details.save("MyHotspot", Secret::copy_from(PASSPHRASE));
        assert_eq!(details.message.get(), "");
        run_until(&event_loop, "the save", || details.message.get() == SAVED);
        assert_eq!(
            details.message_text.color.get(),
            theme.surface_variant_text.get()
        );
        let log = program_log(&dir, "nmcli");
        assert!(log.contains(&format!(
            "connection modify uuid {HOTSPOT} 802-11-wireless.ssid MyHotspot"
        )));
        assert!(log.contains(&format!("connection edit uuid {HOTSPOT}")));
        assert!(!log.iter().any(|line| line.contains(PASSPHRASE)));
        assert!(!log.iter().any(|line| line.starts_with("connection up")));

        // On: "Restarting the hotspot…" at once, the profile brought up again, then "Saved".
        tile.activate();
        run_until(&event_loop, "the hotspot on", || {
            hotspot.enabled.get() && !hotspot.busy.get()
        });
        let ups = |log: &[String]| {
            log.iter()
                .filter(|line| line.starts_with("connection up"))
                .count()
        };
        let before = ups(&program_log(&dir, "nmcli"));
        details.save("MyHotspot", Secret::copy_from(PASSPHRASE));
        assert_eq!(details.message.get(), RESTARTING);
        assert_eq!(
            details.message_text.color.get(),
            theme.surface_variant_text.get()
        );
        run_until(&event_loop, "the restart", || {
            details.message.get() == SAVED
        });
        assert_eq!(ups(&program_log(&dir, "nmcli")), before + 1);
    }

    #[test]
    fn the_dry_run_only_logs_a_save() {
        let event_loop = event_loop();
        let (shell, dir, tile) = setup("hotspot-details-dry", true);
        let hotspot = shell.hotspot();
        run_until(&event_loop, "the profile", || hotspot.configured.get());
        tile.stand_in.set(false);
        let details = HotspotDetails::new(&details_args(&shell, &tile));
        details.save("MyHotspot", Secret::copy_from(PASSPHRASE));
        run_for(&event_loop, Duration::from_millis(300));
        assert_eq!(details.message.get(), "");
        assert!(
            !program_log(&dir, "nmcli")
                .iter()
                .any(|line| line.contains("modify"))
        );
    }
}
