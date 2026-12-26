// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/QuickSettingsContent.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: `Quickshell.screens.length === 1` is `screen_names.len() == 1`; the details Loader makes `TileDetails` for
// "wifi" and "bluetooth", `QsDetailsHost` for any other name, only while it shows (a new name makes a new view). The
// pager's tiles in the edit mode are parsed from `QsEditState.shownOrder` (`key:size`, the size after the last colon)
// through `model.legacy`.
//
// Owner: p2-quick-settings.

use std::cell::RefCell;
use std::rc::Rc;

use hyper_shell_logic::shade::qs_pages as pages;
use hyper_shell_logic::shade::shade_layout::Dimensions;
use hyper_shell_logic::shade::tiles::tile_catalog::{TileSize, TileSpec};
use hypertk::{Column, Item, Memo, Prop, Subscription};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::shade::media_card::MediaCard;
use crate::shade::qs_edit_strip::QsEditStrip;
use crate::shade::qs_page_dots::QsPageDots;
use crate::shade::qs_pager::QsPager;
use crate::shade::qs_slider::QsSlider;
use crate::shade::quick_settings_model::{QuickSettingsModel, TileView, cloned};
use crate::shade::tile_details::TileDetails;
use crate::shade::tiles::qs_details_host::QsDetailsHost;

/// The details view shown in place of the tiles.
#[derive(Clone)]
pub enum DetailsView {
    /// TileDetails' lists ("wifi", "bluetooth").
    Lists(Rc<TileDetails>),
    /// A tile's own details under QsDetailsHost's title row.
    Host(Rc<QsDetailsHost>),
}

impl DetailsView {
    /// The view's root item.
    pub fn item(&self) -> &Item {
        match self {
            DetailsView::Lists(details) => &details.item,
            DetailsView::Host(host) => &host.item,
        }
    }
}

/// Quick settings below their toolbar: the sliders, the tiles in pages with their dots, the media player; a tile's
/// details take the place of all of it; in the edit mode the tiles and the edit strip.
#[allow(
    dead_code,
    reason = "the QML component's interface (docs/SHELL.md section 3): members kept as the QML declares them; some are read only by tests or later phases"
)]
pub struct QuickSettingsContent {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    pub model: Rc<QuickSettingsModel>,
    /// `dims`.
    pub dims: Memo<Dimensions>,
    /// `columns`.
    pub columns: Prop<usize>,
    /// `maxDetailsHeight`.
    pub max_details_height: Prop<f64>,
    /// `availableHeight`: 0 while not known.
    pub available_height: Prop<f64>,
    /// `resourceRows`.
    pub resource_rows: Prop<usize>,
    /// `showBrightness`.
    pub show_brightness: Memo<bool>,
    /// `editing`.
    pub editing: Memo<bool>,
    /// `details`.
    pub details: Memo<String>,
    /// `showMedia`.
    pub show_media: Memo<bool>,
    /// `showSliders`.
    pub show_sliders: Memo<bool>,
    /// `pager`.
    pub pager: Rc<QsPager>,
    /// `strip`.
    pub strip: Rc<QsEditStrip>,
    /// `tileRoom`.
    pub tile_room: Memo<f64>,
    /// `rows`.
    pub rows: Memo<usize>,
    shell: Shell,
    column: Column,
    dots: Rc<QsPageDots>,
    brightness_slider: Rc<QsSlider>,
    volume_slider: Rc<QsSlider>,
    media: Rc<MediaCard>,
    details_view: RefCell<Option<DetailsView>>,
    _sliders: Column,
    _pages: Column,
    _watch: RefCell<Option<Subscription>>,
}

/// The tiles of `shownOrder` ("key:size,...") as the pager draws them.
fn tiles_of_order(model: &QuickSettingsModel, order: &str) -> Vec<TileView> {
    order
        .split(',')
        .filter(|item| !item.is_empty())
        .filter_map(|item| {
            let at = item.rfind(':')?;
            let size = if &item[at + 1..] == "large" {
                TileSize::Large
            } else {
                TileSize::Small
            };
            model.legacy(&TileSpec {
                key: item[..at].to_owned(),
                size,
            })
        })
        .collect()
}

/// Identity, as QML compares objects.
impl PartialEq for QuickSettingsContent {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl QuickSettingsContent {
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        model: Rc<QuickSettingsModel>,
        dims: Memo<Dimensions>,
    ) -> Rc<QuickSettingsContent> {
        let item = Item::new();
        let columns = Prop::new(4_usize);
        let max_details_height = Prop::bound(cloned!(profile => move || profile.dp(400.0)));
        let available_height = Prop::new(0.0_f64);
        let resource_rows = Prop::new(4_usize);
        let edit_state = model.edit_state.clone();
        let screen_name = profile.screen.name.clone();

        // brightnessctl sets the built-in panel's backlight: the slider shows on that screen, or on the only one.
        let show_brightness = {
            let (available, screen_names, name) = (
                model.brightness.available.clone(),
                shell.screen_names.clone(),
                screen_name.clone(),
            );
            Memo::new(move || {
                available.get()
                    && (["eDP", "LVDS", "DSI"]
                        .iter()
                        .any(|prefix| name.starts_with(prefix))
                        || screen_names.with(Vec::len) == 1)
            })
        };
        let editing = {
            let (editing, screen, name) = (
                edit_state.editing.clone(),
                edit_state.screen.clone(),
                screen_name.clone(),
            );
            Memo::new(move || editing.get() && screen.get() == name)
        };
        let details = {
            let (editing, details) = (editing.clone(), shell.shade_control.details.clone());
            Memo::new(move || {
                if editing.get() {
                    String::new()
                } else {
                    details.get()
                }
            })
        };
        let show_media = {
            let (editing, player) = (editing.clone(), model.player.clone());
            Memo::new(move || !editing.get() && player.with(Option::is_some))
        };
        let show_sliders = {
            let (editing, details, show_brightness, sink) = (
                editing.clone(),
                details.clone(),
                show_brightness.clone(),
                model.sink.clone(),
            );
            Memo::new(move || {
                !editing.get()
                    && details.with(String::is_empty)
                    && (show_brightness.get() || sink.with(Option::is_some))
            })
        };

        // overlay_qs_layout_vertical_padding between the groups (res/values/shade_dimens.xml).
        let column = Column::new();
        item.add_child(&column);
        {
            let width = item.width.clone();
            column.width.bind(move || width.get());
        }
        column
            .spacing
            .bind(cloned!(profile => move || profile.dp(16.0) as f32));
        {
            let height = column.implicit_height.clone();
            item.implicit_height.bind(move || height.get());
        }

        let sliders = Column::new();
        column.add_child(&sliders);
        sliders
            .visible
            .bind(cloned!(show_sliders => move || show_sliders.get()));
        {
            let width = column.width.clone();
            sliders.width.bind(move || width.get());
        }
        sliders
            .spacing
            .bind(cloned!(profile => move || profile.dp(4.0) as f32));

        let brightness_slider = QsSlider::new(shell, profile.clone(), dims.clone());
        sliders.add_child(&brightness_slider.item);
        brightness_slider
            .item
            .visible
            .bind(cloned!(show_brightness => move || show_brightness.get()));
        {
            let width = sliders.width.clone();
            brightness_slider.item.width.bind(move || width.get());
        }
        {
            let value = model.brightness.value.clone();
            brightness_slider.value.bind(move || value.get());
        }
        brightness_slider.icon.set("brightness_medium".to_owned());
        brightness_slider
            .accessible_name
            .set("Brightness".to_owned());
        {
            let brightness = model.brightness.clone();
            brightness_slider
                .moved
                .connect(move |value| brightness.set(*value))
                .detach();
        }

        let volume_slider = QsSlider::new(shell, profile.clone(), dims.clone());
        sliders.add_child(&volume_slider.item);
        {
            let sink = model.sink.clone();
            volume_slider
                .item
                .visible
                .bind(move || sink.with(Option::is_some));
        }
        {
            let width = sliders.width.clone();
            volume_slider.item.width.bind(move || width.get());
        }
        {
            let (muted, volume) = (model.muted.clone(), model.volume.clone());
            volume_slider
                .value
                .bind(move || if muted.get() { 0.0 } else { volume.get() });
        }
        {
            let (muted, volume) = (model.muted.clone(), model.volume.clone());
            volume_slider.icon.bind(move || {
                let volume = volume.get();
                if muted.get() || volume <= 0.0 {
                    "volume_off"
                } else if volume < 0.5 {
                    "volume_down"
                } else {
                    "volume_up"
                }
                .to_owned()
            });
        }
        volume_slider.icon_clickable.set(true);
        volume_slider.accessible_name.set("Volume".to_owned());
        {
            let model = Rc::downgrade(&model);
            volume_slider
                .moved
                .connect(move |value| {
                    if let Some(model) = model.upgrade() {
                        model.set_volume(*value);
                    }
                })
                .detach();
        }
        {
            let model = Rc::downgrade(&model);
            volume_slider
                .icon_clicked
                .connect(move |_| {
                    if let Some(model) = model.upgrade() {
                        model.toggle_mute();
                    }
                })
                .detach();
        }

        // The pages and their dots, one block: AOSP's footer with the dots sits right under the pages.
        let pages_block = Column::new();
        column.add_child(&pages_block);
        pages_block
            .visible
            .bind(cloned!(details => move || details.with(String::is_empty)));
        {
            let width = column.width.clone();
            pages_block.width.bind(move || width.get());
        }
        pages_block
            .spacing
            .bind(cloned!(profile => move || profile.dp(4.0) as f32));

        let pager = QsPager::new(shell, profile.clone(), dims.clone());
        pages_block.add_child(&pager.item);
        {
            let width = pages_block.width.clone();
            pager.item.width.bind(move || width.get());
        }
        {
            // In the edit mode from QsEditState.shownOrder, a string: only a change of the order or of a size makes
            // new tiles, not every move of a drag.
            let (editing, order, tiles, model) = (
                editing.clone(),
                edit_state.shown_order.clone(),
                model.tiles.clone(),
                Rc::downgrade(&model),
            );
            pager.tiles.bind(move || {
                if editing.get() {
                    let order = order.get();
                    model
                        .upgrade()
                        .map(|model| tiles_of_order(&model, &order))
                        .unwrap_or_default()
                } else {
                    tiles.get()
                }
            });
        }
        {
            let columns = columns.clone();
            pager.columns.bind(move || columns.get());
        }
        {
            let editing = editing.clone();
            pager.editing.bind(move || editing.get());
        }
        {
            let selected = edit_state.selected_key.clone();
            pager.selected_key.bind(move || selected.get());
        }
        {
            let drag = edit_state.drag.clone();
            pager.dragged_key.bind(move || {
                drag.with(|drag| drag.as_ref().map(|d| d.key.clone()).unwrap_or_default())
            });
        }
        {
            let details = shell.shade_control.details.clone();
            pager
                .details_requested
                .connect(move |name| details.set(name.clone()))
                .detach();
        }

        let dots = QsPageDots::new(shell, profile.clone());
        pages_block.add_child(&dots.item);
        {
            let width = pages_block.width.clone();
            dots.item.width.bind(move || width.get());
        }
        {
            let count = pager.count.clone();
            dots.count.bind(move || count.get());
        }
        {
            let current = pager.current_page.clone();
            dots.current_page.bind(move || current.get());
        }
        {
            let position = pager.position.clone();
            dots.position.bind(move || position.get());
        }
        {
            let pager = Rc::downgrade(&pager);
            dots.page_requested
                .connect(move |page| {
                    if let Some(pager) = pager.upgrade() {
                        pager.go_to(*page, true);
                    }
                })
                .detach();
        }

        let strip = QsEditStrip::new(shell, profile.clone(), edit_state.clone());
        column.add_child(&strip.item);
        strip
            .item
            .visible
            .bind(cloned!(editing => move || editing.get()));
        {
            let width = column.width.clone();
            strip.item.width.bind(move || width.get());
        }

        let media = MediaCard::new(shell, profile.clone());
        column.add_child(&media.item);
        media
            .item
            .visible
            .bind(cloned!(details, show_media => move || {
                details.with(String::is_empty) && show_media.get()
            }));
        {
            let width = column.width.clone();
            media.item.width.bind(move || width.get());
        }
        {
            let player = model.player.clone();
            media.player.bind(move || player.get());
        }

        // What the rows of a page have room for: the room less the sliders, the media card, the dots (always counted)
        // and the edit strip.
        let tile_room = {
            let (available_height, show_sliders, sliders_height, show_media, media_height, spacing) = (
                available_height.clone(),
                show_sliders.clone(),
                sliders.implicit_height.clone(),
                show_media.clone(),
                media.item.implicit_height.clone(),
                column.spacing.clone(),
            );
            let (editing, strip_height, profile) = (
                editing.clone(),
                strip.item.implicit_height.clone(),
                profile.clone(),
            );
            Memo::new(move || {
                let available = available_height.get();
                if available <= 0.0 {
                    return 0.0;
                }
                let spacing = f64::from(spacing.get());
                let sliders = if show_sliders.get() {
                    f64::from(sliders_height.get()) + spacing
                } else {
                    0.0
                };
                let media = if show_media.get() {
                    f64::from(media_height.get()) + spacing
                } else {
                    0.0
                };
                let dots = profile.dp(pages::DOTS_HEIGHT_DP) + spacing;
                let strip = if editing.get() {
                    f64::from(strip_height.get()) + spacing
                } else {
                    0.0
                };
                available - sliders - media - dots - strip
            })
        };
        let rows = Memo::new(cloned!(resource_rows, tile_room, profile, dims => move || {
            pages::page_rows(
                resource_rows.get(),
                tile_room.get(),
                profile.dp(dims.get().tile_height),
                profile.dp(8.0),
            )
        }));
        {
            let rows = rows.clone();
            pager.rows.bind(move || rows.get());
        }

        let content = Rc::new(QuickSettingsContent {
            item,
            profile,
            model,
            dims,
            columns,
            max_details_height,
            available_height,
            resource_rows,
            show_brightness,
            editing,
            details,
            show_media,
            show_sliders,
            pager,
            strip,
            tile_room,
            rows,
            shell: shell.clone(),
            column,
            dots,
            brightness_slider,
            volume_slider,
            media,
            details_view: RefCell::new(None),
            _sliders: sliders,
            _pages: pages_block,
            _watch: RefCell::new(None),
        });
        content.load_details(&content.details.get_untracked());
        let weak = Rc::downgrade(&content);
        let watch = content.details.on_change(move |name| {
            if let Some(content) = weak.upgrade() {
                content.load_details(name);
            }
        });
        *content._watch.borrow_mut() = Some(watch);
        content
    }

    /// The details Loader: made only while it shows (it scans for networks or devices as long as it exists).
    fn load_details(&self, name: &str) {
        if let Some(view) = self.details_view.borrow_mut().take() {
            view.item().destroy();
        }
        if name.is_empty() {
            return;
        }
        let max_list_height = {
            let (profile, max) = (self.profile.clone(), self.max_details_height.clone());
            move || profile.dp(120.0).max(max.get() - profile.dp(56.0))
        };
        let view = if name == "wifi" || name == "bluetooth" {
            let details =
                TileDetails::new(&self.shell, self.profile.clone(), self.model.clone(), name);
            details.max_list_height.bind(max_list_height);
            {
                let control = self.shell.shade_control.clone();
                details
                    .back_requested
                    .connect(move |_| control.details.set(String::new()))
                    .detach();
            }
            DetailsView::Lists(details)
        } else {
            let host = QsDetailsHost::new(&self.shell, self.profile.clone());
            host.tile.set(self.model.registry.def(name));
            host.max_list_height.bind(max_list_height);
            {
                let control = self.shell.shade_control.clone();
                host.back_requested
                    .connect(move |_| control.details.set(String::new()))
                    .detach();
            }
            DetailsView::Host(host)
        };
        let item = view.item().clone();
        self.column.insert_child(0, &item);
        {
            let width = self.column.width.clone();
            item.width.bind(move || width.get());
        }
        *self.details_view.borrow_mut() = Some(view);
    }

    /// The details view shown, if any (the Loader's item).
    #[allow(
        dead_code,
        reason = "the QML function's counterpart (docs/SHELL.md section 3), used by the edit mode's host, the dev IPC or the tests"
    )]
    pub fn details_view(&self) -> Option<DetailsView> {
        self.details_view.borrow().clone()
    }

    /// The page dots and the two sliders (tests).
    #[cfg(test)]
    pub(crate) fn test_parts(
        &self,
    ) -> (
        &Rc<QsPageDots>,
        &Rc<QsSlider>,
        &Rc<QsSlider>,
        &Rc<MediaCard>,
    ) {
        (
            &self.dots,
            &self.brightness_slider,
            &self.volume_slider,
            &self.media,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::{DetailsView, QuickSettingsContent};
    use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
    use crate::services::audio::AudioNode;
    use crate::shade::quick_settings_model::test_support::{dims, model, profile, shell};

    #[test]
    fn rows_from_the_room() {
        let shell = shell();
        let model = model(&shell);
        let profile = profile(&shell);
        let content = QuickSettingsContent::new(&shell, profile.clone(), model.clone(), dims());
        let window = HeadlessWindow::new(Size::new(500.0, 900.0));
        window.content_item().add_child(&content.item);
        content.item.width.set(400.0);
        window.frame(Duration::from_millis(16));
        // No room known: the resource's rows.
        assert_eq!(content.tile_room.get(), 0.0);
        assert_eq!(content.rows.get(), 4);
        assert_eq!(content.pager.rows.get(), 4);
        // No backlight and no sink: no sliders; the dots are always counted.
        assert!(!content.show_brightness.get());
        assert!(!content.show_sliders.get());
        let spacing = profile.dp(16.0);
        let (s, h) = (profile.dp(8.0), profile.dp(72.0));
        content.available_height.set(300.0);
        let room = 300.0 - (profile.dp(24.0) + spacing);
        assert!((content.tile_room.get() - room).abs() < 1e-3);
        let fit = ((room + s) / (h + s)).floor().max(1.0) as usize;
        assert_eq!(content.rows.get(), fit.min(4));
        // A sink: the volume slider, whose height is taken from the room.
        shell.services.audio.default_sink.set(Some(AudioNode {
            id: 7,
            has_audio: true,
            volume: 0.3,
            ..AudioNode::default()
        }));
        window.frame(Duration::from_millis(32));
        assert!(content.show_sliders.get());
        let (_, brightness, volume, _) = content.test_parts();
        assert!(!brightness.item.visible.get());
        assert!(volume.item.visible.get());
        assert_eq!(volume.value.get(), 0.3);
        assert_eq!(volume.icon.get(), "volume_down");
        let slider_height = f64::from(volume.item.implicit_height.get());
        let room = 300.0 - (slider_height + spacing) - (profile.dp(24.0) + spacing);
        assert!((content.tile_room.get() - room).abs() < 1e-3);
        volume.moved.emit(0.8);
        assert_eq!(
            shell.services.audio.recorded(),
            ["mute 7 false", "volume 7 0.8"]
        );
        // The pager's tiles are the model's.
        assert_eq!(content.pager.tiles.get(), model.tiles.get());
    }

    #[test]
    fn details_take_the_place_of_the_tiles() {
        let shell = shell();
        let model = model(&shell);
        let profile = profile(&shell);
        let content = QuickSettingsContent::new(&shell, profile.clone(), model.clone(), dims());
        let window = HeadlessWindow::new(Size::new(500.0, 900.0));
        window.content_item().add_child(&content.item);
        content.item.width.set(400.0);
        assert!(content.details_view().is_none());
        // A tile asks for its details: the details host over its tile, the pages hidden.
        content.pager.details_requested.emit("printers".into());
        assert_eq!(shell.shade_control.details.get(), "printers");
        let Some(DetailsView::Host(host)) = content.details_view() else {
            panic!("the details host");
        };
        assert!(std::rc::Rc::ptr_eq(
            &host.tile.get().unwrap(),
            &model.registry.def("printers").unwrap()
        ));
        assert!(!content._pages.visible.get());
        assert_eq!(host.item.width.get(), 400.0);
        // maxListHeight: max(120 dp, maxDetailsHeight - 56 dp).
        content.max_details_height.set(1000.0);
        assert_eq!(host.max_list_height.get(), 1000.0 - profile.dp(56.0));
        content.max_details_height.set(0.0);
        assert_eq!(host.max_list_height.get(), profile.dp(120.0));
        // Wi-Fi: TileDetails' lists; back leaves them.
        shell.shade_control.details.set("wifi".into());
        assert!(host.item.is_destroyed());
        let Some(DetailsView::Lists(lists)) = content.details_view() else {
            panic!("the lists");
        };
        assert_eq!(lists.kind, "wifi");
        lists.back_requested.emit(());
        assert_eq!(shell.shade_control.details.get(), "");
        assert!(content.details_view().is_none());
        assert!(content._pages.visible.get());
        // The edit mode: no details, the strip, the tiles from QsEditState.shownOrder.
        shell.shade_control.details.set("printers".into());
        model.edit_state.begin("HEADLESS-1");
        assert!(content.editing.get());
        assert_eq!(content.details.get(), "");
        assert!(content.details_view().is_none());
        assert!(content.strip.item.visible.get());
        model.edit_state.resize("internet", false);
        let tiles = content.pager.tiles.get();
        assert_eq!(tiles[0].key, "internet");
        assert_eq!(tiles[0].span, 1);
        assert_eq!(tiles.len(), 9);
        // Another screen's edit mode is not this one's.
        model.edit_state.screen.set("OTHER".into());
        assert!(!content.editing.get());
    }

    /// A headless shell with these screens and a backlight (`Brightness.available`).
    fn shell_with_backlight(screens: &[&str]) -> crate::context::Shell {
        let shell = crate::context::ShellContext::headless(crate::context::HeadlessOptions {
            screen_names: screens.iter().map(|name| (*name).to_owned()).collect(),
            ..crate::context::HeadlessOptions::default()
        });
        let backlight = &shell.services.backlight;
        backlight.device.set("intel_backlight".to_owned());
        backlight.max.set(1000.0);
        backlight.raw.set(Some(400.0));
        shell
    }

    /// `showBrightness` of the content on the screen `name`.
    fn shows_brightness(shell: &crate::context::Shell, name: &str) -> bool {
        let profile = ScreenProfile::new(shell, ScreenInfo::fixed(name, 1280.0, 720.0, 1.0));
        let content = QuickSettingsContent::new(shell, profile, model(shell), dims());
        content.show_brightness.get()
    }

    #[test]
    fn brightness_shows_on_the_built_in_panel_or_the_only_screen() {
        // QuickSettingsContent.qml: `model.brightness.available && (/^(eDP|LVDS|DSI)/.test(profile.screen.name) ||
        // Quickshell.screens.length === 1)`.
        let shell = shell_with_backlight(&["eDP-1", "DP-1", "LVDS-1", "DSI-1"]);
        assert!(model(&shell).brightness.available.get());
        for name in ["eDP-1", "LVDS-1", "DSI-1", "eDP"] {
            assert!(shows_brightness(&shell, name), "{name}");
        }
        // Another screen of several, and a name that only contains a panel's prefix.
        for name in ["DP-1", "HDMI-A-2", "Virtual-eDP-1", "edp-1"] {
            assert!(!shows_brightness(&shell, name), "{name}");
        }
        // The only screen, whatever its name.
        let single = shell_with_backlight(&["DP-1"]);
        assert!(shows_brightness(&single, "DP-1"));
        // The slider follows it, and the sliders' row shows without a sink.
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("eDP-1", 1280.0, 720.0, 1.0));
        let content = QuickSettingsContent::new(&shell, profile, model(&shell), dims());
        let window = HeadlessWindow::new(Size::new(500.0, 900.0));
        window.content_item().add_child(&content.item);
        content.item.width.set(400.0);
        window.frame(Duration::from_millis(16));
        assert!(content.show_sliders.get());
        let (_, brightness, volume, _) = content.test_parts();
        assert!(brightness.item.visible.get());
        assert!(!volume.item.visible.get());
        assert_eq!(brightness.value.get(), 0.4);
        // Without a backlight, not even on the built-in panel or the only screen.
        let dark = crate::context::ShellContext::headless(crate::context::HeadlessOptions {
            screen_names: vec!["eDP-1".to_owned()],
            ..crate::context::HeadlessOptions::default()
        });
        assert!(!shows_brightness(&dark, "eDP-1"));
    }

    /// Every item of a tree has finite geometry.
    fn finite(item: &hypertk::Item) -> bool {
        let geometry = [
            item.x.get(),
            item.y.get(),
            item.width.get(),
            item.height.get(),
            item.opacity.get(),
        ];
        geometry.iter().all(|value| value.is_finite()) && item.children().iter().all(finite)
    }

    #[test]
    fn geometry_stays_finite_at_any_size() {
        let shell = shell();
        let model = model(&shell);
        let profile = profile(&shell);
        let content = QuickSettingsContent::new(&shell, profile, model.clone(), dims());
        let window = HeadlessWindow::new(Size::new(500.0, 900.0));
        window.content_item().add_child(&content.item);
        window.frame(Duration::from_millis(16));
        // Before any width is given, and at a width.
        assert!(finite(&content.item));
        content.item.width.set(400.0);
        content.available_height.set(500.0);
        window.frame(Duration::from_millis(32));
        assert!(finite(&content.item));
        assert!(content.item.implicit_height.get() > 0.0);
        model.edit_state.begin("HEADLESS-1");
        window.frame(Duration::from_millis(48));
        assert!(finite(&content.item));
    }
}
