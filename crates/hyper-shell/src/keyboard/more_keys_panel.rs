// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/MoreKeysPanel.qml
// See LICENSES/Apache-2.0.txt.
// The panel follows LatinIME (AOSP android17-qpr2-release), Apache-2.0, as the QML file describes it.
//
// The long-press panel (LatinIME MoreKeysKeyboardView): the more keys of a key laid out by more_keys above it, the key
// under the finger lit; lifting the finger types it, lifting it away from the panel types nothing.
//
// PORT: the Repeater over `panelData.keys` makes the keys' items again whenever the panel changes (a new panel is a
// new model, as the QML's array). `layer.effect: MultiEffect` is a `MultiEffect` holding the background;
// `fontSizeMode: Text.HorizontalFit` is key_item's `FittedText`.
//
// Owner: p4-keyboard-phone (docs/SHELL-P4.md).

use std::cell::RefCell;
use std::rc::Rc;

use hyper_shell_logic::keyboard::more_keys::{Panel, PanelKey};
use hypertk::{HAlign, Item, Memo, MultiEffect, Prop, Rectangle};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::keyboard::key_item::{FittedText, LABEL_RATIO, LETTER_RATIO, MINIMUM_RATIO};

macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// One more key's item (the Repeater's delegate).
#[allow(dead_code, reason = "the delegate's parts, read by the tests")]
struct MoreKeyItem {
    item: Item,
    /// `selected`.
    selected: Memo<bool>,
    highlight: Rectangle,
    label: FittedText,
}

/// The panel of more keys (`MoreKeysPanel.qml`).
#[allow(
    dead_code,
    reason = "members of MoreKeysPanel.qml's interface and its parts, read by the tests"
)]
pub struct MoreKeysPanel {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `panelData`: `more_keys::panel`, none while closed.
    pub panel: Prop<Option<Panel>>,
    /// `selectedIndex` (-1: none).
    pub selected_index: Prop<i64>,
    /// `keyHeight`: the parent key's height, for the letters' size.
    pub key_height: Prop<f64>,
    background: Rectangle,
    keys: Rc<RefCell<Vec<MoreKeyItem>>>,
}

impl MoreKeysPanel {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, parent: &Item) -> Rc<MoreKeysPanel> {
        let theme = shell.theme.clone();
        let item = Item::new();
        parent.add_child(&item);
        let panel: Prop<Option<Panel>> = Prop::new(None);
        let selected_index = Prop::new(-1_i64);
        let key_height = Prop::new(0.0);

        cloned!(panel => item.visible.bind(move || panel.with(Option::is_some)));
        cloned!(panel => item.x.bind(move || panel.with(|p| p.as_ref().map_or(0.0, |p| p.x)) as f32));
        cloned!(panel => item.y.bind(move || panel.with(|p| p.as_ref().map_or(0.0, |p| p.y)) as f32));
        cloned!(panel => item.width.bind(move || panel.with(|p| p.as_ref().map_or(0.0, |p| p.width)) as f32));
        cloned!(panel => item.height.bind(move || panel.with(|p| p.as_ref().map_or(0.0, |p| p.height)) as f32));

        let effect = MultiEffect::new();
        item.add_child(&effect);
        effect.anchors().fill(Some(&item));
        effect.shadow_enabled.set(true);
        cloned!(theme => effect.shadow_color.bind(move || Theme::with_alpha(theme.shadow.get(), 0.35)));
        effect.shadow_blur.set(0.8);
        cloned!(profile => effect.shadow_vertical_offset.bind(move || profile.dp(3.0) as f32));
        let background = Rectangle::new();
        effect.add_child(&background);
        background.anchors().fill(Some(&effect));
        cloned!(profile => background.radius.bind(move || profile.surface_radius(12.0) as f32));
        cloned!(theme => background.color.bind(move || theme.surface_container_highest.get()));

        // The Repeater's container: the keys after the background.
        let holder = Item::new();
        item.add_child(&holder);
        let keys: Rc<RefCell<Vec<MoreKeyItem>>> = Rc::new(RefCell::new(Vec::new()));
        let rebuild = {
            let (shell, profile, holder, keys, selected_index, key_height) = (
                shell.clone(),
                profile.clone(),
                holder.clone(),
                keys.clone(),
                selected_index.clone(),
                key_height.clone(),
            );
            move |panel: &Option<Panel>| {
                let old = std::mem::take(&mut *keys.borrow_mut());
                for key in old {
                    key.item.destroy();
                }
                let made: Vec<MoreKeyItem> = panel
                    .iter()
                    .flat_map(|panel| panel.keys.iter())
                    .map(|key| {
                        more_key(&shell, &profile, &holder, key, &selected_index, &key_height)
                    })
                    .collect();
                *keys.borrow_mut() = made;
            }
        };
        item.scope().add(panel.on_change(rebuild));

        Rc::new(MoreKeysPanel {
            item,
            profile,
            panel,
            selected_index,
            key_height,
            background,
            keys,
        })
    }
}

/// The Repeater's delegate for `key`.
fn more_key(
    shell: &Shell,
    profile: &Rc<ScreenProfile>,
    parent: &Item,
    key: &PanelKey,
    selected_index: &Prop<i64>,
    key_height: &Prop<f64>,
) -> MoreKeyItem {
    let theme = shell.theme.clone();
    let item = Item::new();
    parent.add_child(&item);
    item.x.set(key.x as f32);
    item.y.set(key.y as f32);
    item.width.set(key.width as f32);
    item.height.set(key.height as f32);
    let index = key.index as i64;
    let selected = cloned!(selected_index => Memo::new(move || selected_index.get() == index));

    let highlight = Rectangle::new();
    item.add_child(&highlight);
    highlight.anchors().fill(Some(&item));
    cloned!(profile => highlight.anchors().margins.bind(move || profile.dp(3.0) as f32));
    cloned!(profile => highlight.radius.bind(move || profile.surface_radius(8.0) as f32));
    cloned!(selected => highlight.visible.bind(move || selected.get()));
    cloned!(theme => highlight.color.bind(move || theme.primary.get()));

    let label = FittedText::new(shell, &item);
    label.text.anchors().center_in(Some(&item));
    {
        let (profile, width) = (profile.clone(), item.width.clone());
        label
            .text
            .width
            .bind(move || (f64::from(width.get()) - profile.dp(4.0)) as f32);
    }
    label.text.text.set(key.label.clone());
    cloned!(theme, selected => label.text.color.bind(move || {
        if selected.get() { theme.primary_text.get() } else { theme.surface_text.get() }
    }));
    label.text.horizontal_alignment.set(HAlign::Center);
    cloned!(key_height => label.minimum.bind(move || (key_height.get() * MINIMUM_RATIO).max(1.0)));
    let ratio = if key.label.chars().count() > 1 {
        LABEL_RATIO
    } else {
        LETTER_RATIO
    };
    cloned!(key_height => label.size.bind(move || (key_height.get() * ratio).max(1.0)));

    MoreKeyItem {
        item,
        selected,
        highlight,
        label,
    }
}

#[cfg(test)]
mod tests {
    use hyper_shell_logic::geometry::Rect;
    use hyper_shell_logic::keyboard::layouts;
    use hyper_shell_logic::keyboard::more_keys;
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    #[test]
    fn the_panel_shows_its_keys_and_lights_the_selected_one() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 720.0, 1280.0, 1.0));
        let window = HeadlessWindow::new(Size::new(720.0, 1280.0));
        let panel = MoreKeysPanel::new(&shell, profile, &window.content_item());
        assert!(!panel.item.visible.get());
        assert!(panel.keys.borrow().is_empty());

        // e's more keys in LatinIME's Polish table (ę and the digit 3).
        let list = layouts::more_keys_pl("e").expect("e has Polish more keys");
        let mut entries: Vec<&str> = list.to_vec();
        entries.push("3");
        let more = layouts::parse_more_keys(&entries);
        let data = more_keys::panel(
            &Rect::new(144.0, 400.0, 72.0, 80.0),
            &more,
            720.0,
            72.0,
            80.0,
            1.0,
            None,
        );
        panel.key_height.set(80.0);
        panel.panel.set(Some(data.clone()));
        assert!(panel.item.visible.get());
        assert_eq!(panel.item.x.get(), data.x as f32);
        assert_eq!(panel.item.y.get(), data.y as f32);
        assert_eq!(panel.item.width.get(), data.width as f32);
        assert_eq!(panel.item.height.get(), data.height as f32);
        let keys = panel.keys.borrow();
        assert_eq!(keys.len(), data.keys.len());
        for (item, key) in keys.iter().zip(&data.keys) {
            assert_eq!(item.label.text.text.get(), key.label);
            assert_eq!(item.item.x.get(), key.x as f32);
            assert_eq!(item.item.width.get(), key.width as f32);
            assert_eq!(item.label.size.get(), 80.0 * 0.55, "one letter: 55 %");
            assert_eq!(item.label.minimum.get(), 80.0 * 0.2);
        }
        assert!(keys.iter().all(|key| !key.highlight.visible.get()));
        drop(keys);

        panel.selected_index.set(1);
        let keys = panel.keys.borrow();
        assert!(keys[1].selected.get() && keys[1].highlight.visible.get());
        assert!(!keys[0].highlight.visible.get());
        assert_eq!(
            keys[1].label.text.color.get(),
            shell.theme.primary_text.get()
        );
        assert_eq!(
            keys[0].label.text.color.get(),
            shell.theme.surface_text.get()
        );
        assert_eq!(keys[1].highlight.color.get(), shell.theme.primary.get());
        drop(keys);

        panel.panel.set(None);
        assert!(!panel.item.visible.get());
        assert!(panel.keys.borrow().is_empty());
    }

    #[test]
    fn labels_longer_than_a_letter_use_the_label_ratio() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 720.0, 1280.0, 1.0));
        let window = HeadlessWindow::new(Size::new(720.0, 1280.0));
        let panel = MoreKeysPanel::new(&shell, profile, &window.content_item());
        let more = layouts::parse_more_keys(&["!fixedColumnOrder!2", "!hasLabels!", "AM", "PM"]);
        let data = more_keys::panel(
            &Rect::new(500.0, 400.0, 72.0, 80.0),
            &more,
            720.0,
            72.0,
            80.0,
            1.0,
            None,
        );
        panel.key_height.set(50.0);
        panel.panel.set(Some(data));
        let keys = panel.keys.borrow();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].label.size.get(), 50.0 * 0.34);
    }
}
