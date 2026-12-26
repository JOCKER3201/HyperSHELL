// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/QsDetailsHost.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the Loader of the tile's details is the details view made with `QsTileDef::make_details` whenever the tile
// changes (`DetailsArgs` carry `tile`, `profile` and `maxListHeight`); its item's width is bound to the host's.
//
// Owner: p2-quick-settings.

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::text::Elide;
use hypertk::{Column, Item, Prop, Signal, Subscription, Text};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::shade::quick_settings_model::cloned;
use crate::shade::tiles::qs_tile_def::{DetailsArgs, QsTileDef, TileDetailsView};
use crate::widgets::icon::{pixel_size, text};
use crate::widgets::round_icon_button::RoundIconButton;
use crate::widgets::toggle_switch::ToggleSwitch;

/// A tile's details in place of the tiles: a title row (back, the title, a switch for a toggle tile), then the tile's
/// own details view.
#[allow(
    dead_code,
    reason = "the QML component's interface (docs/SHELL.md section 3): members kept as the QML declares them; some are read only by tests or later phases"
)]
pub struct QsDetailsHost {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `tile`.
    pub tile: Prop<Option<Rc<QsTileDef>>>,
    /// `maxListHeight`: `dp(400)` unless set.
    pub max_list_height: Prop<f64>,
    /// `backRequested`.
    pub back_requested: Signal<()>,
    shell: Shell,
    column: Column,
    title: Text,
    back: Rc<RoundIconButton>,
    toggle_switch: Rc<ToggleSwitch>,
    view: RefCell<Option<Rc<dyn TileDetailsView>>>,
    _watch: RefCell<Option<Subscription>>,
}

/// Identity, as QML compares objects (`Prop<Option<Rc<QsDetailsHost>>>` changes when the object does).
impl PartialEq for QsDetailsHost {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl QsDetailsHost {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<QsDetailsHost> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let tile: Prop<Option<Rc<QsTileDef>>> = Prop::new(None);
        let max_list_height = Prop::bound(cloned!(profile => move || profile.dp(400.0)));
        let back_requested: Signal<()> = Signal::new();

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
        {
            let back_requested = back_requested.clone();
            back.clicked
                .connect(move |_| back_requested.emit(()))
                .detach();
        }

        let toggle_switch = ToggleSwitch::new(shell, profile.clone());
        title_row.add_child(&toggle_switch.item);
        toggle_switch.item.visible.bind(cloned!(tile => move || {
            tile.with(|t| t.as_ref().is_some_and(|t| t.toggles.get()))
        }));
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
        toggle_switch.checked.bind(cloned!(tile => move || {
            tile.with(|t| t.as_ref().is_some_and(|t| t.active.get()))
        }));
        toggle_switch.item.enabled.bind(cloned!(tile => move || {
            tile.with(|t| t.as_ref().is_some_and(|t| t.available.get()))
        }));
        {
            let tile = tile.clone();
            toggle_switch
                .toggled
                .connect(move |_| {
                    if let Some(tile) = tile.get_untracked() {
                        tile.activate();
                    }
                })
                .detach();
        }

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
            let (row_width, title_x, visible, switch_x) = (
                title_row.width.clone(),
                title.x.clone(),
                toggle_switch.item.visible.clone(),
                toggle_switch.item.x.clone(),
            );
            title.width.bind(move || {
                let right = if visible.get() {
                    switch_x.get()
                } else {
                    row_width.get()
                };
                (right - title_x.get()).max(0.0)
            });
        }
        title
            .anchors()
            .vertical_center(Some(title_row.vertical_center()));
        title.text.bind(cloned!(tile => move || {
            tile.with(|t| t.as_ref().map(|t| t.details_title.get()).unwrap_or_default())
        }));
        title
            .color
            .bind(cloned!(theme => move || theme.surface_text.get()));
        title.elide.set(Elide::End);
        title
            .font_size
            .bind(cloned!(profile => move || pixel_size(profile.dp(20.0))));

        let host = Rc::new(QsDetailsHost {
            item,
            profile,
            tile,
            max_list_height,
            back_requested,
            shell: shell.clone(),
            column,
            title,
            back,
            toggle_switch,
            view: RefCell::new(None),
            _watch: RefCell::new(None),
        });
        host.load(host.tile.get_untracked());
        let weak = Rc::downgrade(&host);
        let watch = host.tile.on_change(move |tile| {
            if let Some(host) = weak.upgrade() {
                host.load(tile.clone());
            }
        });
        *host._watch.borrow_mut() = Some(watch);
        host
    }

    /// The Loader: the tile's details view, or none.
    fn load(&self, tile: Option<Rc<QsTileDef>>) {
        if let Some(view) = self.view.borrow_mut().take() {
            view.item().destroy();
        }
        let Some(tile) = tile else {
            return;
        };
        let args = DetailsArgs {
            shell: self.shell.clone(),
            tile: tile.clone(),
            profile: self.profile.clone(),
            max_list_height: self.max_list_height.read_only(),
        };
        let Some(view) = tile.make_details(&args) else {
            return;
        };
        let view_item = view.item().clone();
        self.column.add_child(&view_item);
        {
            let width = self.column.width.clone();
            view_item.width.bind(move || width.get());
        }
        *self.view.borrow_mut() = Some(view);
    }

    /// The details view shown (tests).
    #[cfg(test)]
    pub(crate) fn view(&self) -> Option<Rc<dyn TileDetailsView>> {
        self.view.borrow().clone()
    }

    /// The title, the back button and the switch (tests).
    #[cfg(test)]
    pub(crate) fn title_row(&self) -> (&Text, &Rc<RoundIconButton>, &Rc<ToggleSwitch>) {
        (&self.title, &self.back, &self.toggle_switch)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::QsDetailsHost;
    use crate::shade::quick_settings_model::test_support::{model, profile, shell};

    #[test]
    fn title_row_switch_and_view() {
        let shell = shell();
        let model = model(&shell);
        let profile = profile(&shell);
        let host = QsDetailsHost::new(&shell, profile.clone());
        let window = HeadlessWindow::new(Size::new(500.0, 600.0));
        window.content_item().add_child(&host.item);
        host.item.width.set(400.0);
        assert!(host.view().is_none());
        assert_eq!(host.max_list_height.get(), profile.dp(400.0));
        // An action tile: no switch; its details view under the title row, as wide as the host.
        let printers = model.registry.def("printers").unwrap();
        host.tile.set(Some(printers.clone()));
        window.frame(Duration::from_millis(16));
        let (title, back, switch) = host.title_row();
        assert_eq!(title.text.get(), "Printers");
        assert!(!switch.item.visible.get());
        let view = host.view().unwrap();
        assert_eq!(view.item().width.get(), 400.0);
        assert_eq!(view.item().parent().map(|p| p.id()), Some(host.column.id()));
        // Under the title row and the spacing (a positioner leaves out an item without height, as Qt's do).
        view.item().height.set(10.0);
        window.frame(Duration::from_millis(32));
        assert_eq!(
            view.item().y.get(),
            profile.dp(48.0) as f32 + profile.dp(8.0) as f32
        );
        // A toggle tile: the switch follows it and toggles it.
        let bt = model.registry.def("bt").unwrap();
        host.tile.set(Some(bt.clone()));
        assert!(view.item().is_destroyed());
        let (title, _, switch) = host.title_row();
        assert_eq!(title.text.get(), "Bluetooth");
        assert!(switch.item.visible.get());
        assert!(!switch.checked.get());
        switch.toggled.emit(());
        assert!(bt.active.get());
        assert!(switch.checked.get());
        bt.available.set(false);
        assert!(!switch.item.enabled.get());
        bt.details_title.set("Bluetooth devices".into());
        assert_eq!(title.text.get(), "Bluetooth devices");
        let backs = Rc::new(Cell::new(0));
        {
            let backs = backs.clone();
            host.back_requested
                .connect(move |_| backs.set(backs.get() + 1))
                .detach();
        }
        back.clicked.emit(());
        assert_eq!(backs.get(), 1);
        host.tile.set(None);
        assert!(host.view().is_none());
    }
}
