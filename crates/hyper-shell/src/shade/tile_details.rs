// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/TileDetails.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the networks and devices are the adapters' snapshots; a network's password is typed into a `TextInput`
// (password echo) and handed on as a `Secret` with `Network::connect_network_with_psk`, the field cleared after; the
// field is announced to the on-screen keyboard as `wifi-password:<screen>` (KeyboardState::focus_shell_field).
// `askingFor` is the network's id. The ListView is a Flickable over a column of rows (remade when the items change,
// as the QML ListView over a new array is); the password row is one field moved under the row it asks for, so that a
// scan's update does not drop what is being typed. `Component.onDestruction` is the view's `Drop` (and the item's
// destruction): scanning stops. `shadeLayout.sortNetworks`/`sortDevices` sort the snapshots' logic forms; each
// sorted entry is matched back to the first snapshot of that form not yet taken.
//
// Owner: p2-quick-settings.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use hyper_shell_logic::shade::shade_layout;
use hypertk::a11y::Role;
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, DeviceSet, Keysym};
use hypertk::text::Elide;
use hypertk::{
    BoundsBehavior, Column, EchoMode, Flickable, HAlign, HoverHandler, Item, Memo, Prop, Rectangle,
    Signal, Subscription, TapHandler, Text, TextInput, VAlign,
};

use crate::context::Shell;
use crate::core::keyboard_state::ShellFieldCallbacks;
use crate::core::screen_profile::ScreenProfile;
use crate::services::agents::Secret;
use crate::services::bluetooth::{BluetoothDevice, BluetoothDeviceState};
use crate::services::network::{WifiNetwork, WifiSecurity};
use crate::shade::quick_settings_model::{QuickSettingsModel, cloned};
use crate::shade::tiles::qs_tile_def::QsTileDef;
use crate::widgets::icon::{Icon, families, pixel_size, text};
use crate::widgets::round_icon_button::RoundIconButton;
use crate::widgets::toggle_switch::ToggleSwitch;

/// A row of the list: a network or a device.
#[derive(Clone, Debug, PartialEq)]
pub enum DetailsRow {
    Network(crate::services::network::WifiNetwork),
    Device(crate::services::bluetooth::BluetoothDevice),
}

impl DetailsRow {
    fn name(&self) -> &str {
        match self {
            DetailsRow::Network(network) => &network.name,
            DetailsRow::Device(device) => &device.name,
        }
    }

    fn id(&self) -> &str {
        match self {
            DetailsRow::Network(network) => &network.id,
            DetailsRow::Device(device) => &device.id,
        }
    }

    fn connected(&self) -> bool {
        match self {
            DetailsRow::Network(network) => network.connected,
            DetailsRow::Device(device) => device.connected,
        }
    }
}

/// `shadeLayout.sortNetworks` over the snapshots.
fn sort_networks(networks: &[WifiNetwork]) -> Vec<WifiNetwork> {
    let logic: Vec<_> = networks.iter().map(WifiNetwork::to_logic).collect();
    match_back(networks, &logic, &shade_layout::sort_networks(&logic))
}

/// `shadeLayout.sortDevices` over the snapshots.
fn sort_devices(devices: &[BluetoothDevice]) -> Vec<BluetoothDevice> {
    let logic: Vec<_> = devices.iter().map(BluetoothDevice::to_logic).collect();
    match_back(devices, &logic, &shade_layout::sort_devices(&logic))
}

/// The snapshots in the order of `sorted` (logic forms of `items`, some left out): each sorted entry takes the first
/// snapshot of that form not yet taken (equal forms keep their order, as the sorts are stable).
fn match_back<T: Clone, L: PartialEq>(items: &[T], logic: &[L], sorted: &[L]) -> Vec<T> {
    let mut taken = vec![false; items.len()];
    sorted
        .iter()
        .filter_map(|entry| {
            let index = (0..items.len()).find(|i| !taken[*i] && logic[*i] == *entry)?;
            taken[index] = true;
            Some(items[index].clone())
        })
        .collect()
}

/// One row's items.
struct RowItem {
    body: Rectangle,
    _parts: Vec<Rectangle>,
    _icon: Rc<Icon>,
    _texts: (Text, Text),
    _hover: HoverHandler,
    _tap: TapHandler,
}

/// The password field under a network's row.
struct PasswordRow {
    item: Item,
    field: TextInput,
    _frame: Rectangle,
    _placeholder: Text,
    connect: Rc<RoundIconButton>,
    _tap: TapHandler,
}

/// The Wi-Fi networks or the Bluetooth devices in place of the tiles (kind "wifi" or "bluetooth").
#[allow(
    dead_code,
    reason = "the QML component's interface (docs/SHELL.md section 3): members kept as the QML declares them; some are read only by tests or later phases"
)]
pub struct TileDetails {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    pub model: Rc<QuickSettingsModel>,
    /// `kind`: "wifi" or "bluetooth".
    pub kind: String,
    /// `maxListHeight`.
    pub max_list_height: Prop<f64>,
    /// `def`.
    pub def: Memo<Option<Rc<QsTileDef>>>,
    /// `rowHeight`.
    pub row_height: Memo<f64>,
    /// `enabledState`.
    pub enabled_state: Memo<bool>,
    /// `askingFor`: the network whose password is being typed (its id).
    pub asking_for: Prop<Option<String>>,
    /// `items`: sorted (`shadeLayout.sortNetworks`/`sortDevices`).
    pub items: Memo<Vec<DetailsRow>>,
    /// `backRequested`.
    pub back_requested: Signal<()>,
    shell: Shell,
    wifi: bool,
    discovery_started: Cell<bool>,
    list: Flickable,
    rows_column: Column,
    rows: RefCell<Vec<RowItem>>,
    password: PasswordRow,
    title: Text,
    empty: Text,
    toggle_switch: Rc<ToggleSwitch>,
    _back: Rc<RoundIconButton>,
    _column: Column,
    subscriptions: RefCell<Vec<Subscription>>,
}

/// Identity, as QML compares objects (`Prop<Option<Rc<TileDetails>>>` changes when the object does).
impl PartialEq for TileDetails {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl TileDetails {
    /// Scans (Wi-Fi) or discovers (Bluetooth) while it exists.
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        model: Rc<QuickSettingsModel>,
        kind: &str,
    ) -> Rc<TileDetails> {
        let theme = shell.theme.clone();
        let wifi = kind == "wifi";
        let item = Item::new();
        let max_list_height = Prop::bound(cloned!(profile => move || profile.dp(400.0)));
        let def = {
            let (model, kind) = (Rc::downgrade(&model), kind.to_owned());
            Memo::new(move || {
                model
                    .upgrade()
                    .and_then(|model| model.def_for_details(&kind))
            })
        };
        let row_height = Memo::new(cloned!(profile => move || {
            profile.dp(if profile.touch_first.get() { 56.0 } else { 48.0 })
        }));
        let enabled_state = {
            let (wifi_enabled, bluetooth_enabled) =
                (model.wifi_enabled.clone(), model.bluetooth_enabled.clone());
            Memo::new(move || {
                if wifi {
                    wifi_enabled.get()
                } else {
                    bluetooth_enabled.get()
                }
            })
        };
        let asking_for: Prop<Option<String>> = Prop::new(None);
        let items = {
            let (wifi_device, devices) = (
                model.wifi_device.clone(),
                shell.services.bluetooth.devices.clone(),
            );
            let adapter = model.adapter.clone();
            Memo::new(move || {
                if wifi {
                    wifi_device.with(|device| {
                        let networks = device
                            .as_ref()
                            .map(|d| d.networks.clone())
                            .unwrap_or_default();
                        sort_networks(&networks)
                            .into_iter()
                            .map(DetailsRow::Network)
                            .collect()
                    })
                } else if adapter.with(Option::is_some) {
                    sort_devices(&devices.get())
                        .into_iter()
                        .map(DetailsRow::Device)
                        .collect()
                } else {
                    Vec::new()
                }
            })
        };

        let column = Column::new();
        item.add_child(&column);
        {
            let width = item.width.clone();
            column.width.bind(move || width.get());
        }
        column
            .spacing
            .bind(cloned!(profile => move || profile.dp(8.0) as f32));
        {
            let height = column.implicit_height.clone();
            item.implicit_height.bind(move || height.get());
        }

        // The title row: back, the title, the switch.
        let title_row = Item::new();
        column.add_child(&title_row);
        {
            let width = column.width.clone();
            title_row.width.bind(move || width.get());
        }
        title_row
            .height
            .bind(cloned!(profile => move || profile.dp(48.0) as f32));
        let back = RoundIconButton::new(shell, profile.clone());
        title_row.add_child(&back.item);
        back.item
            .anchors()
            .vertical_center(Some(title_row.vertical_center()));
        back.icon.set("arrow_back".to_owned());
        back.label.set("Back".to_owned());
        let toggle_switch = ToggleSwitch::new(shell, profile.clone());
        title_row.add_child(&toggle_switch.item);
        toggle_switch.item.anchors().right(Some(title_row.right()));
        {
            let (profile, margin) = (
                profile.clone(),
                toggle_switch.item.anchors().right_margin.clone(),
            );
            margin.bind(move || profile.dp(4.0) as f32);
        }
        toggle_switch
            .item
            .anchors()
            .vertical_center(Some(title_row.vertical_center()));
        toggle_switch
            .checked
            .bind(cloned!(enabled_state => move || enabled_state.get()));
        let title = text(shell);
        title_row.add_child(&title);
        {
            let (x, width, profile) = (
                back.item.x.clone(),
                back.item.width.clone(),
                profile.clone(),
            );
            title
                .x
                .bind(move || x.get() + width.get() + profile.dp(8.0) as f32);
        }
        {
            let (title_x, switch_x) = (title.x.clone(), toggle_switch.item.x.clone());
            title
                .width
                .bind(move || (switch_x.get() - title_x.get()).max(0.0));
        }
        title
            .anchors()
            .vertical_center(Some(title_row.vertical_center()));
        title.text.bind(cloned!(def => move || {
            let title = def.with(|def| def.as_ref().map(|def| def.details_title.get()).unwrap_or_default());
            if !title.is_empty() {
                title
            } else if wifi {
                "Internet".to_owned()
            } else {
                "Bluetooth".to_owned()
            }
        }));
        title
            .color
            .bind(cloned!(theme => move || theme.surface_text.get()));
        title.elide.set(Elide::End);
        title
            .font_size
            .bind(cloned!(profile => move || pixel_size(profile.dp(20.0))));

        let empty = text(shell);
        column.add_child(&empty);
        empty
            .visible
            .bind(cloned!(items => move || items.with(Vec::is_empty)));
        {
            let width = column.width.clone();
            empty.width.bind(move || width.get());
        }
        empty
            .height
            .bind(cloned!(row_height => move || row_height.get() as f32));
        empty.vertical_alignment.set(VAlign::Center);
        empty.horizontal_alignment.set(HAlign::Center);
        empty.text.bind(cloned!(enabled_state => move || {
            match (enabled_state.get(), wifi) {
                (false, true) => "Wi-Fi is off",
                (false, false) => "Bluetooth is off",
                (true, true) => "Looking for networks…",
                (true, false) => "Looking for devices…",
            }
            .to_owned()
        }));
        empty
            .color
            .bind(cloned!(theme => move || theme.surface_variant_text.get()));
        empty
            .font_size
            .bind(cloned!(profile => move || pixel_size(profile.dp(14.0))));

        // A finger flicks it; a mouse scrolls it with the wheel (a drag is a touch's).
        let list = Flickable::new();
        column.add_child(&list.item);
        list.drag_devices.set(DeviceSet::TOUCH);
        list.bounds_behavior.set(BoundsBehavior::StopAtBounds);
        list.item.clip.set(true);
        {
            let width = column.width.clone();
            list.item.width.bind(move || width.get());
        }
        list.item
            .visible
            .bind(cloned!(items => move || !items.with(Vec::is_empty)));
        let rows_column = Column::new();
        list.add_content(&rows_column);
        {
            let width = list.item.width.clone();
            rows_column.width.bind(move || width.get());
        }
        rows_column
            .spacing
            .bind(cloned!(profile => move || profile.dp(2.0) as f32));
        {
            let height = rows_column.implicit_height.clone();
            list.content_height.bind(move || height.get());
        }
        {
            let (content_height, max_list_height) =
                (list.content_height.clone(), max_list_height.clone());
            list.item
                .height
                .bind(move || content_height.get().min(max_list_height.get() as f32));
        }
        {
            let (content_height, height) = (list.content_height.clone(), list.item.height.clone());
            list.interactive
                .bind(move || content_height.get() > height.get());
        }

        let password = Self::make_password_row(shell, &profile, &row_height);

        let details = Rc::new(TileDetails {
            item,
            profile,
            model,
            kind: kind.to_owned(),
            max_list_height,
            def,
            row_height,
            enabled_state,
            asking_for,
            items,
            back_requested: Signal::new(),
            shell: shell.clone(),
            wifi,
            discovery_started: Cell::new(false),
            list,
            rows_column,
            rows: RefCell::new(Vec::new()),
            password,
            title,
            empty,
            toggle_switch,
            _back: back,
            _column: column,
            subscriptions: RefCell::new(Vec::new()),
        });
        details.connect();
        details.make_rows(&details.items.get_untracked());
        // Component.onCompleted.
        details.start_scanning();
        details
    }

    fn make_password_row(
        shell: &Shell,
        profile: &Rc<ScreenProfile>,
        row_height: &Memo<f64>,
    ) -> PasswordRow {
        let theme = shell.theme.clone();
        let item = Item::new();
        item.height.bind(
            cloned!(row_height, profile => move || (row_height.get() + profile.dp(8.0)) as f32),
        );
        let connect = RoundIconButton::new(shell, profile.clone());
        item.add_child(&connect.item);
        connect.item.anchors().right(Some(item.right()));
        connect
            .item
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        connect.icon.set("arrow_forward".to_owned());
        connect.label.set("Connect".to_owned());
        connect.filled_button.set(true);

        let frame = Rectangle::new();
        item.add_child(&frame);
        {
            let (connect_x, profile) = (connect.item.x.clone(), profile.clone());
            frame
                .width
                .bind(move || (connect_x.get() - profile.dp(8.0) as f32).max(0.0));
        }
        frame
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        frame.height.bind(cloned!(profile => move || {
            profile.dp(if profile.touch_first.get() { 48.0 } else { 40.0 }) as f32
        }));
        frame
            .radius
            .bind(cloned!(profile => move || profile.surface_radius(12.0) as f32));
        frame
            .color
            .bind(cloned!(theme => move || theme.surface_container_highest.get()));

        let field = TextInput::new();
        frame.add_child(&field);
        field.anchors().fill(Some(&frame));
        {
            let (profile, left, right) = (
                profile.clone(),
                field.anchors().left_margin.clone(),
                field.anchors().right_margin.clone(),
            );
            let profile2 = profile.clone();
            left.bind(move || profile.dp(12.0) as f32);
            right.bind(move || profile2.dp(12.0) as f32);
        }
        field.vertical_alignment.set(VAlign::Center);
        field.echo_mode.set(EchoMode::Password);
        field
            .color
            .bind(cloned!(theme => move || theme.surface_text.get()));
        {
            let fonts = shell.fonts.clone();
            field
                .font_families
                .bind(move || families(&fonts.text.get()));
        }
        field
            .font_size
            .bind(cloned!(profile => move || pixel_size(profile.dp(15.0))));
        field.item.clip.set(true);
        {
            let (focus, profile) = (field.item.active_focus(), profile.clone());
            frame
                .border_width
                .bind(move || profile.dp(if focus.get() { 2.0 } else { 1.0 }) as f32);
        }
        {
            let (focus, theme) = (field.item.active_focus(), theme.clone());
            frame.border_color.bind(move || {
                if focus.get() {
                    theme.primary.get()
                } else {
                    theme.outline.get()
                }
            });
        }
        let placeholder = text(shell);
        field.add_child(&placeholder);
        placeholder.anchors().fill(Some(&field));
        placeholder.vertical_alignment.set(VAlign::Center);
        {
            let typed = field.text.clone();
            placeholder
                .visible
                .bind(move || typed.with(String::is_empty));
        }
        placeholder.text.set("Password".to_owned());
        placeholder
            .color
            .bind(cloned!(theme => move || theme.surface_variant_text.get()));
        {
            let fonts = shell.fonts.clone();
            placeholder
                .font_families
                .bind(move || families(&fonts.text.get()));
        }
        {
            let size = field.font_size.clone();
            placeholder.font_size.bind(move || size.get());
        }
        let tap = TapHandler::new(&field);
        PasswordRow {
            item,
            field,
            _frame: frame,
            _placeholder: placeholder,
            connect,
            _tap: tap,
        }
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let mut subscriptions = Vec::new();
        {
            let weak = weak.clone();
            subscriptions.push(self.items.on_change(move |items| {
                if let Some(details) = weak.upgrade() {
                    details.make_rows(items);
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.asking_for.on_change(move |_| {
                if let Some(details) = weak.upgrade() {
                    details.place_password();
                }
            }));
        }
        // onEnabledStateChanged.
        {
            let weak = weak.clone();
            subscriptions.push(self.enabled_state.on_change(move |_| {
                if let Some(details) = weak.upgrade() {
                    details.start_scanning();
                }
            }));
        }
        {
            let weak = weak.clone();
            self.toggle_switch
                .toggled
                .connect(move |_| {
                    if let Some(details) = weak.upgrade() {
                        details.toggle();
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            self._back
                .clicked
                .connect(move |_| {
                    if let Some(details) = weak.upgrade() {
                        details.back_requested.emit(());
                    }
                })
                .detach();
        }
        // The password field.
        let field = &self.password.field;
        {
            let weak = weak.clone();
            self.password
                .connect
                .clicked
                .connect(move |_| {
                    if let Some(details) = weak.upgrade() {
                        details.connect_with_password();
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            field
                .accepted
                .connect(move |_| {
                    if let Some(details) = weak.upgrade() {
                        details.connect_with_password();
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            subscriptions.push(field.item.visible.on_change(move |visible| {
                if *visible && let Some(details) = weak.upgrade() {
                    details.password.field.item.force_active_focus();
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(field.item.active_focus().on_change(move |focused| {
                let Some(details) = weak.upgrade() else {
                    return;
                };
                if *focused {
                    details.announce();
                } else {
                    details
                        .shell
                        .keyboard_state
                        .blur_shell_field(&details.field_id());
                }
            }));
        }
        {
            let weak = weak.clone();
            self.password
                ._tap
                .tapped
                .connect(move |_| {
                    if let Some(details) = weak.upgrade() {
                        details.announce();
                    }
                })
                .detach();
        }
        *self.subscriptions.borrow_mut() = subscriptions;
    }

    /// `fieldId`.
    fn field_id(&self) -> String {
        format!("wifi-password:{}", self.profile.screen.name)
    }

    /// The password field's `announce()`: the on-screen keyboard types into it while it has the focus.
    fn announce(self: &Rc<Self>) {
        let field = self.password.field.clone();
        let insert = {
            let field = field.clone();
            Rc::new(move |text: &str| field.insert(field.cursor_position.get_untracked(), text))
                as Rc<dyn Fn(&str)>
        };
        let backspace = {
            let field = field.clone();
            Rc::new(move || {
                let (start, end) = (
                    field.selection_start.get_untracked(),
                    field.selection_end.get_untracked(),
                );
                if start != end {
                    field.remove(start, end);
                } else {
                    let cursor = field.cursor_position.get_untracked();
                    if cursor > 0 {
                        let text = field.text.get_untracked();
                        let previous = hypertk::text::editing::prev_grapheme(&text, cursor);
                        field.remove(previous, cursor);
                    }
                }
            }) as Rc<dyn Fn()>
        };
        let enter = {
            let weak: Weak<TileDetails> = Rc::downgrade(self);
            Rc::new(move || {
                if let Some(details) = weak.upgrade() {
                    details.connect_with_password();
                }
            }) as Rc<dyn Fn()>
        };
        let key = {
            let field = field.clone();
            Rc::new(move |name: &str| {
                let text = field.text.get_untracked();
                let cursor = field.cursor_position.get_untracked();
                if name == "Left" {
                    field
                        .cursor_position
                        .set(hypertk::text::editing::prev_grapheme(&text, cursor));
                } else if name == "Right" {
                    field
                        .cursor_position
                        .set(hypertk::text::editing::next_grapheme(&text, cursor));
                }
            }) as Rc<dyn Fn(&str)>
        };
        self.shell.keyboard_state.focus_shell_field(
            &self.field_id(),
            "password",
            &self.profile.screen.name,
            ShellFieldCallbacks {
                insert,
                backspace,
                enter,
                key,
                auto_show: true,
            },
        );
    }

    /// The Connect button's `onClicked`: the typed password goes to NetworkManager as a `Secret`; the field is
    /// cleared.
    fn connect_with_password(&self) {
        let field = &self.password.field;
        let typed = field.text.get_untracked();
        field.text.set(String::new());
        let target = self.asking_for.get_untracked().and_then(|id| {
            self.items
                .get_untracked()
                .into_iter()
                .find_map(|row| match row {
                    DetailsRow::Network(network) if network.id == id => Some(network),
                    _ => None,
                })
        });
        if !typed.is_empty()
            && let Some(network) = target
        {
            let psk = Secret::new(typed);
            let what = format!("connect to {} with a password", network.name);
            let device = self.model.wifi_device.get_untracked().map(|d| d.id);
            let network_service = self.shell.services.network.clone();
            let mut psk = Some(psk);
            self.change(&what, || {
                if let (Some(device), Some(psk)) = (device, psk.take()) {
                    network_service.connect_network_with_psk(&device, &network.id, psk);
                }
            });
            // A dry run drops the secret here (zeroed).
            drop(psk);
        } else {
            // Zeroed as a secret would be: the typed text never outlives the field.
            drop(Secret::new(typed));
        }
        self.asking_for.set(None);
    }

    /// The rows of `items` (the ListView's delegates).
    fn make_rows(self: &Rc<Self>, items: &[DetailsRow]) {
        for row in self.rows.borrow_mut().drain(..) {
            row.body.destroy();
        }
        let count = items.len();
        let rows: Vec<RowItem> = items
            .iter()
            .enumerate()
            .map(|(index, row)| self.make_row(index, count, row.clone()))
            .collect();
        *self.rows.borrow_mut() = rows;
        self.place_password();
    }

    /// The password row goes under the row it asks for (hidden when there is none).
    fn place_password(&self) {
        let asking = self.asking_for.get_untracked();
        let items = self.items.get_untracked();
        let index = asking
            .as_ref()
            .and_then(|id| items.iter().position(|row| row.id() == id));
        let item = &self.password.item;
        match index {
            Some(index) => {
                item.set_parent(None);
                self.rows_column.insert_child(index + 1, item);
                let width = self.rows_column.width.clone();
                item.width.bind(move || width.get());
                item.visible.set(true);
            }
            None => {
                item.visible.set(false);
                item.set_parent(None);
            }
        }
    }

    fn make_row(self: &Rc<Self>, index: usize, count: usize, row: DetailsRow) -> RowItem {
        let theme = self.shell.theme.clone();
        let profile = self.profile.clone();
        let connected = row.connected();
        let body = Rectangle::new();
        self.rows_column.add_child(&body);
        {
            let width = self.rows_column.width.clone();
            body.width.bind(move || width.get());
        }
        {
            let row_height = self.row_height.clone();
            body.height.bind(move || row_height.get() as f32);
        }
        // Android's details list: rounded groups; the first and last rows rounder.
        let top = index == 0;
        let bottom = index + 1 == count;
        body.top_left_radius
            .bind(cloned!(profile => move || profile.group_radius(top) as f32));
        body.top_right_radius
            .bind(cloned!(profile => move || profile.group_radius(top) as f32));
        body.bottom_left_radius
            .bind(cloned!(profile => move || profile.group_radius(bottom) as f32));
        body.bottom_right_radius
            .bind(cloned!(profile => move || profile.group_radius(bottom) as f32));
        body.color.bind(cloned!(theme => move || {
            if connected {
                theme.primary_container.get()
            } else {
                theme.surface_container_highest.get()
            }
        }));
        body.active_focus_on_tab().set(true);
        let status = self.status_of(&row);
        let accessible = body.accessible();
        accessible.role.set(Role::Button);
        accessible.name.set(format!("{}, {status}", row.name()));
        {
            let (weak, row) = (Rc::downgrade(self), row.clone());
            body.on_key(move |event| {
                if is_press(event) && matches!(event.keysym, Keysym::RETURN | Keysym::SPACE) {
                    if let Some(details) = weak.upgrade() {
                        details.activate(&row);
                    }
                    return true;
                }
                false
            })
            .detach();
        }
        let text_color = Memo::new(cloned!(theme => move || {
            if connected {
                theme.primary_container_text.get()
            } else {
                theme.surface_text.get()
            }
        }));
        let layer = Rectangle::new();
        body.add_child(&layer);
        layer.anchors().fill(Some(&body));
        for (from, to) in [
            (&body.top_left_radius, &layer.top_left_radius),
            (&body.top_right_radius, &layer.top_right_radius),
            (&body.bottom_left_radius, &layer.bottom_left_radius),
            (&body.bottom_right_radius, &layer.bottom_right_radius),
        ] {
            let from = from.clone();
            to.bind(move || from.get());
        }
        layer
            .color
            .bind(cloned!(text_color => move || text_color.get()));
        let ring = Rectangle::new();
        body.add_child(&ring);
        ring.anchors().fill(Some(&body));
        ring.radius
            .bind(cloned!(profile => move || profile.surface_radius(8.0) as f32));
        ring.color.set(Color::TRANSPARENT);
        ring.border_width
            .bind(cloned!(profile => move || profile.dp(2.0) as f32));
        ring.border_color
            .bind(cloned!(theme => move || theme.secondary.get()));
        {
            let focus = body.active_focus();
            ring.visible.bind(move || focus.get());
        }

        let icon = Icon::new(&self.shell);
        body.add_child(&icon.item);
        icon.item
            .x
            .bind(cloned!(profile => move || profile.dp(16.0) as f32));
        icon.item
            .anchors()
            .vertical_center(Some(body.vertical_center()));
        icon.name.set(self.icon_of(&row));
        icon.size.bind(cloned!(profile => move || profile.dp(24.0)));
        icon.color
            .bind(cloned!(text_color => move || text_color.get()));
        icon.filled.set(true);

        let name = text(&self.shell);
        let state = text(&self.shell);
        for (label, size) in [(&name, 15.0), (&state, 13.0)] {
            body.add_child(label);
            {
                let (icon_x, icon_width, profile) = (
                    icon.item.x.clone(),
                    icon.item.width.clone(),
                    profile.clone(),
                );
                label
                    .x
                    .bind(move || icon_x.get() + icon_width.get() + profile.dp(16.0) as f32);
            }
            {
                let (width, x, profile) = (body.width.clone(), label.x.clone(), profile.clone());
                label
                    .width
                    .bind(move || (width.get() - profile.dp(16.0) as f32 - x.get()).max(0.0));
            }
            label
                .color
                .bind(cloned!(text_color => move || text_color.get()));
            label.elide.set(Elide::End);
            label
                .font_size
                .bind(cloned!(profile => move || pixel_size(profile.dp(size))));
        }
        name.text.set(row.name().to_owned());
        state.text.set(status);
        state.opacity.set(0.75);
        // The two lines centred together.
        {
            let (height, name_h, state_h) = (
                body.height.clone(),
                name.height.clone(),
                state.height.clone(),
            );
            name.y
                .bind(move || (height.get() - name_h.get() - state_h.get()) / 2.0);
        }
        {
            let (name_y, name_h) = (name.y.clone(), name.height.clone());
            state.y.bind(move || name_y.get() + name_h.get());
        }

        let hover = HoverHandler::new(&body);
        hover.accepted_devices.set(DeviceSet::POINTER);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let tap = TapHandler::new(&body);
        {
            let (weak, row) = (Rc::downgrade(self), row.clone());
            tap.tapped
                .connect(move |_| {
                    if let Some(details) = weak.upgrade() {
                        details.activate(&row);
                    }
                })
                .detach();
        }
        {
            let (pressed, hovered) = (tap.pressed.clone(), hover.hovered.clone());
            layer.opacity.bind(move || {
                if pressed.get() {
                    0.12
                } else if hovered.get() {
                    0.08
                } else {
                    0.0
                }
            });
        }
        RowItem {
            body,
            _parts: vec![layer, ring],
            _icon: icon,
            _texts: (name, state),
            _hover: hover,
            _tap: tap,
        }
    }

    /// `change(what, action)`: through the tile's `run`.
    pub fn change(&self, what: &str, action: impl FnOnce()) {
        match self.def.get_untracked() {
            Some(def) => {
                def.run(what, action);
            }
            None => action(),
        }
    }

    /// `toggle()`.
    pub fn toggle(&self) {
        if let Some(def) = self.def.get_untracked() {
            def.activate();
        }
    }

    /// `activate(item)`.
    pub fn activate(&self, row: &DetailsRow) {
        match row {
            DetailsRow::Network(network) => {
                let device = self.model.wifi_device.get_untracked().map(|d| d.id);
                let service = self.shell.services.network.clone();
                if network.connected {
                    self.change(&format!("disconnect from {}", network.name), || {
                        if let Some(device) = &device {
                            service.disconnect_network(device, &network.id);
                        }
                    });
                } else if network.known
                    || matches!(network.security, WifiSecurity::Open | WifiSecurity::Owe)
                {
                    self.change(&format!("connect to {}", network.name), || {
                        if let Some(device) = &device {
                            service.connect_network(device, &network.id);
                        }
                    });
                } else {
                    let asking = self.asking_for.get_untracked();
                    self.asking_for
                        .set(if asking.as_deref() == Some(network.id.as_str()) {
                            None
                        } else {
                            Some(network.id.clone())
                        });
                }
            }
            DetailsRow::Device(device) => {
                let service = self.shell.services.bluetooth.clone();
                if device.connected {
                    self.change(&format!("disconnect {}", device.name), || {
                        service.disconnect_device(&device.id);
                    });
                } else if device.paired || device.bonded {
                    self.change(&format!("connect {}", device.name), || {
                        service.connect_device(&device.id);
                    });
                } else {
                    self.change(&format!("pair {}", device.name), || {
                        service.pair_device(&device.id);
                    });
                }
            }
        }
    }

    /// `statusOf(item)`.
    pub fn status_of(&self, row: &DetailsRow) -> String {
        match row {
            DetailsRow::Network(network) => if network.connected {
                "Connected"
            } else if network.state_changing {
                "Connecting…"
            } else if network.known {
                "Saved"
            } else if network.security == WifiSecurity::Open {
                "Open"
            } else {
                "Secured"
            }
            .to_owned(),
            DetailsRow::Device(device) => {
                if device.state == BluetoothDeviceState::Connecting {
                    "Connecting…".to_owned()
                } else if device.connected {
                    if device.battery_available {
                        format!(
                            "Connected, battery {}%",
                            hyper_shell_logic::js::number_to_string(hyper_shell_logic::js::round(
                                device.battery * 100.0
                            ))
                        )
                    } else {
                        "Connected".to_owned()
                    }
                } else if device.pairing {
                    "Pairing…".to_owned()
                } else if device.paired || device.bonded {
                    "Saved".to_owned()
                } else {
                    "Available".to_owned()
                }
            }
        }
    }

    /// `iconOf(item)`.
    pub fn icon_of(&self, row: &DetailsRow) -> String {
        match row {
            DetailsRow::Network(network) => {
                let icon = shade_layout::wifi_icon(network.signal_strength);
                if network.security == WifiSecurity::Open {
                    return icon.to_owned();
                }
                if icon == "signal_wifi_4_bar" {
                    return "signal_wifi_4_bar_lock".to_owned();
                }
                // `/^network_wifi_(\d)_bar$/` → `network_wifi_$1_bar_locked`.
                if let Some(digit) = icon
                    .strip_prefix("network_wifi_")
                    .and_then(|rest| rest.strip_suffix("_bar"))
                    .filter(|digit| digit.len() == 1 && digit.chars().all(|c| c.is_ascii_digit()))
                {
                    return format!("network_wifi_{digit}_bar_locked");
                }
                icon.to_owned()
            }
            DetailsRow::Device(device) => {
                let icon = device.icon.as_str();
                if icon.contains("audio") || icon.contains("headset") {
                    "headphones"
                } else if icon.contains("input-keyboard") {
                    "keyboard"
                } else if icon.contains("input-mouse") {
                    "mouse"
                } else if icon.contains("phone") {
                    "smartphone"
                } else if icon.contains("computer") {
                    "computer"
                } else {
                    "bluetooth"
                }
                .to_owned()
            }
        }
    }

    /// `startScanning()`.
    pub fn start_scanning(&self) {
        // A scan or a discovery changes the radio's state: the dry run leaves it alone.
        if self
            .def
            .get_untracked()
            .is_some_and(|def| def.dry_run.get_untracked())
        {
            log::info!(
                "quick settings: dry run, would {}",
                if self.wifi {
                    "scan for networks"
                } else {
                    "look for Bluetooth devices"
                }
            );
            return;
        }
        if self.wifi {
            if let Some(device) = self.model.wifi_device.get_untracked() {
                self.shell
                    .services
                    .network
                    .set_scanner_enabled(&device.id, true);
            }
        } else if let Some(adapter) = self.model.adapter.get_untracked()
            && adapter.enabled
            && !adapter.discovering
        {
            self.shell.services.bluetooth.set_discovering(true);
            self.discovery_started.set(true);
        }
    }

    /// `stopScanning()` (also when the view goes).
    pub fn stop_scanning(&self) {
        if let Some(device) = self.model.wifi_device.get_untracked() {
            self.shell
                .services
                .network
                .set_scanner_enabled(&device.id, false);
        }
        if self.discovery_started.get() && self.model.adapter.get_untracked().is_some() {
            self.shell.services.bluetooth.set_discovering(false);
        }
        self.discovery_started.set(false);
    }

    /// The rows' bodies, the title, the empty text and the password field (tests).
    #[cfg(test)]
    pub(crate) fn test_parts(&self) -> (Vec<Rectangle>, &Text, &Text, &TextInput, &Item) {
        (
            self.rows
                .borrow()
                .iter()
                .map(|row| row.body.clone())
                .collect(),
            &self.title,
            &self.empty,
            &self.password.field,
            &self.password.item,
        )
    }
}

impl Drop for TileDetails {
    fn drop(&mut self) {
        // Component.onDestruction: stopScanning(), and the keyboard lets go of the field.
        self.stop_scanning();
        self.shell.keyboard_state.blur_shell_field(&self.field_id());
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::{DetailsRow, TileDetails};
    use crate::context::DevHooks;
    use crate::core::nm_connections::test_support::{capture_log, log_lines};
    use crate::services::bluetooth::{BluetoothAdapter, BluetoothDevice, BluetoothDeviceState};
    use crate::services::network::{DeviceType, NetworkDevice, WifiNetwork, WifiSecurity};
    use crate::shade::quick_settings_model::test_support::{model, profile, shell, shell_with};

    fn network(id: &str, name: &str, strength: f64) -> WifiNetwork {
        WifiNetwork {
            id: id.into(),
            name: name.into(),
            signal_strength: strength,
            security: WifiSecurity::Wpa2Psk,
            ..WifiNetwork::default()
        }
    }

    fn wifi(shell: &crate::context::Shell) {
        shell.services.network.wifi_enabled.set(true);
        shell.services.network.devices.set(vec![NetworkDevice {
            id: "wlan".into(),
            kind: DeviceType::Wifi,
            networks: vec![
                network("61", "a", 0.3),
                WifiNetwork {
                    connected: true,
                    ..network("62", "b", 0.5)
                },
                WifiNetwork {
                    known: true,
                    ..network("63", "c", 0.9)
                },
                network("", "", 1.0),
                WifiNetwork {
                    security: WifiSecurity::Open,
                    ..network("64", "d", 0.9)
                },
            ],
            ..NetworkDevice::default()
        }]);
    }

    fn names(details: &TileDetails) -> Vec<String> {
        details
            .items
            .get()
            .iter()
            .map(|row| row.name().to_owned())
            .collect()
    }

    #[test]
    fn wifi_networks_sorted_with_their_states() {
        let shell = shell();
        let model = model(&shell);
        wifi(&shell);
        let details = TileDetails::new(&shell, profile(&shell), model.clone(), "wifi");
        // shadeLayout.sortNetworks: connected, known, by strength, by name; nameless ones left out.
        assert_eq!(names(&details), ["b", "c", "d", "a"]);
        let rows = details.items.get();
        let status: Vec<String> = rows.iter().map(|row| details.status_of(row)).collect();
        assert_eq!(status, ["Connected", "Saved", "Open", "Secured"]);
        let icons: Vec<String> = rows.iter().map(|row| details.icon_of(row)).collect();
        assert_eq!(
            icons,
            [
                "network_wifi_2_bar_locked",
                "signal_wifi_4_bar_lock",
                "signal_wifi_4_bar",
                "network_wifi_2_bar_locked"
            ]
        );
        let connecting = DetailsRow::Network(WifiNetwork {
            state_changing: true,
            ..network("65", "e", 0.1)
        });
        assert_eq!(details.status_of(&connecting), "Connecting…");
        assert_eq!(details.icon_of(&connecting), "network_wifi_1_bar_locked");
        // The title: Internet's.
        let (bodies, title, empty, ..) = details.test_parts();
        assert_eq!(bodies.len(), 4);
        assert_eq!(title.text.get(), "Internet");
        assert!(!empty.visible.get());
        // It scans while it exists.
        assert_eq!(shell.services.network.recorded(), ["scanner wlan true"]);
        drop(bodies);
        drop(details);
        assert_eq!(shell.services.network.recorded(), ["scanner wlan false"]);
    }

    #[test]
    fn activating_networks_and_the_password() {
        let capturing = capture_log();
        let shell = shell();
        let model = model(&shell);
        wifi(&shell);
        let details = TileDetails::new(&shell, profile(&shell), model.clone(), "wifi");
        let window = HeadlessWindow::new(Size::new(500.0, 800.0));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        window.frame(Duration::from_millis(16));
        shell.services.network.recorded();
        let rows = details.items.get();
        details.activate(&rows[0]);
        details.activate(&rows[1]);
        details.activate(&rows[2]);
        assert_eq!(
            shell.services.network.recorded(),
            ["disconnect wlan 62", "connect wlan 63", "connect wlan 64"]
        );
        // A new secured network asks for its password under its row; a second click closes it.
        details.activate(&rows[3]);
        assert_eq!(details.asking_for.get().as_deref(), Some("61"));
        let (.., field, password_row) = details.test_parts();
        assert!(password_row.visible.get());
        assert_eq!(
            password_row.parent().map(|p| p.id()),
            Some(details.rows_column.id())
        );
        details.activate(&rows[3]);
        assert_eq!(details.asking_for.get(), None);
        assert!(!password_row.visible.get());
        // The typed password goes to the adapter as a Secret, the field is cleared.
        details.activate(&rows[3]);
        field.text.set("made-up-passphrase-1".into());
        details.connect_with_password();
        assert_eq!(field.text.get(), "");
        assert_eq!(details.asking_for.get(), None);
        assert_eq!(shell.services.network.recorded(), ["connect-psk wlan 61"]);
        // An empty field connects nothing.
        details.activate(&rows[3]);
        details.connect_with_password();
        assert!(shell.services.network.recorded().is_empty());
        if capturing {
            assert!(
                log_lines()
                    .iter()
                    .all(|line| !line.contains("made-up-passphrase-1"))
            );
        }
        // The switch is the tile's activate().
        details.toggle();
        assert!(model.registry.def("internet").unwrap().active.get());
    }

    #[test]
    fn dry_run_logs_scans_and_changes() {
        let capturing = capture_log();
        let shell = shell_with(DevHooks {
            dev_dryrun: true,
            ..DevHooks::default()
        });
        let model = model(&shell);
        wifi(&shell);
        let details = TileDetails::new(&shell, profile(&shell), model.clone(), "wifi");
        let rows = details.items.get();
        details.activate(&rows[0]);
        // Only stopping the scan reaches the adapter (it changes nothing that was started).
        assert!(shell.services.network.recorded().is_empty());
        if capturing {
            let lines = log_lines();
            assert!(
                lines.contains(&"INFO quick settings: dry run, would scan for networks".to_owned())
            );
            assert!(
                lines.contains(&"INFO quick settings: dry run, would disconnect from b".to_owned())
            );
        }
    }

    fn device(id: &str, name: &str) -> BluetoothDevice {
        BluetoothDevice {
            id: id.into(),
            name: name.into(),
            ..BluetoothDevice::default()
        }
    }

    #[test]
    fn bluetooth_devices_and_discovery() {
        let shell = shell();
        let model = model(&shell);
        let bluetooth = &shell.services.bluetooth;
        // Without an adapter: no devices, "Bluetooth is off", no discovery.
        let details = TileDetails::new(&shell, profile(&shell), model.clone(), "bluetooth");
        let (_, title, empty, ..) = details.test_parts();
        assert_eq!(title.text.get(), "Bluetooth");
        assert!(empty.visible.get());
        assert_eq!(empty.text.get(), "Bluetooth is off");
        assert!(bluetooth.recorded().is_empty());
        // The adapter turns on: discovery starts (onEnabledStateChanged).
        bluetooth.devices.set(vec![
            device("/d/1", "Mouse"),
            BluetoothDevice {
                connected: true,
                battery_available: true,
                battery: 0.456,
                icon: "audio-headset".into(),
                ..device("/d/2", "Headset")
            },
            BluetoothDevice {
                paired: true,
                icon: "input-keyboard".into(),
                ..device("/d/3", "Keyboard")
            },
            device("/d/4", ""),
        ]);
        bluetooth.adapter.set(Some(BluetoothAdapter {
            id: "/hci0".into(),
            enabled: true,
            ..BluetoothAdapter::default()
        }));
        assert_eq!(bluetooth.recorded(), ["discovering true"]);
        assert_eq!(empty.text.get(), "Looking for devices…");
        assert_eq!(names(&details), ["Headset", "Keyboard", "Mouse"]);
        let rows = details.items.get();
        let status: Vec<String> = rows.iter().map(|row| details.status_of(row)).collect();
        assert_eq!(status, ["Connected, battery 46%", "Saved", "Available"]);
        let icons: Vec<String> = rows.iter().map(|row| details.icon_of(row)).collect();
        assert_eq!(icons, ["headphones", "keyboard", "bluetooth"]);
        let pairing = DetailsRow::Device(BluetoothDevice {
            pairing: true,
            ..device("/d/5", "Phone")
        });
        assert_eq!(details.status_of(&pairing), "Pairing…");
        let connecting = DetailsRow::Device(BluetoothDevice {
            state: BluetoothDeviceState::Connecting,
            icon: "phone".into(),
            ..device("/d/6", "Phone")
        });
        assert_eq!(details.status_of(&connecting), "Connecting…");
        assert_eq!(details.icon_of(&connecting), "smartphone");
        for row in &rows {
            details.activate(row);
        }
        assert_eq!(
            bluetooth.recorded(),
            ["disconnect /d/2", "connect /d/3", "pair /d/1"]
        );
        // The discovery it started stops with it.
        drop(details);
        assert_eq!(bluetooth.recorded(), ["discovering false"]);
    }
}
