// hyper-shell, no QML counterpart: tests of the list rows' data: the builders, and what decides whether a row's items
// are rebuilt (docs/SETTINGS.md: DMS's grouped rows). The drawn rows are tested on the pages that use them.
//
// Owner: settings-connectivity.

use super::*;

#[test]
fn a_row_starts_enabled_and_not_clickable() {
    let row = RowData::new("k", "Title", "Hint");
    assert_eq!(row.key, "k");
    assert!(row.enabled && !row.clickable && !row.busy && !row.selected);
    assert!(row.icon.is_empty() && row.trailing.is_empty());
}

#[test]
fn the_builders_set_one_thing_each() {
    let row = RowData::new("k", "T", "H")
        .icon("wifi")
        .clickable()
        .selected(true)
        .busy(true)
        .enabled(false)
        .trail(Trail::Toggle {
            id: "t",
            on: true,
            enabled: true,
        });
    assert_eq!(row.icon, "wifi");
    assert!(row.clickable && row.selected && row.busy && !row.enabled);
    assert_eq!(
        row.trailing,
        [Trail::Toggle {
            id: "t",
            on: true,
            enabled: true
        }]
    );
}

#[test]
fn a_changed_label_or_value_keeps_the_shape_but_a_changed_item_changes_it() {
    let button = |label: &str| Trail::Button {
        id: "go",
        label: label.to_owned(),
        style: TrailStyle::Tonal,
        enabled: true,
    };
    let a = RowData::new("k", "T", "H").trail(button("Connect"));
    let b = RowData::new("k", "T", "H2").trail(button("Disconnect"));
    assert_eq!(
        a.shape(),
        b.shape(),
        "labels follow the data without a rebuild"
    );
    let c = RowData::new("k", "T", "H").trail(Trail::Toggle {
        id: "go",
        on: true,
        enabled: true,
    });
    assert_ne!(a.shape(), c.shape());
    let d = RowData::new("k", "T", "H").trail(Trail::Button {
        id: "go",
        label: "Connect".into(),
        style: TrailStyle::Danger,
        enabled: true,
    });
    assert_ne!(a.shape(), d.shape(), "another style is another item");
    let e = RowData::new("k", "T", "H").trail(Trail::Icon {
        id: "other",
        icon: "info",
        name: "Info",
        enabled: true,
    });
    assert_ne!(c.shape(), e.shape());
}

#[test]
fn what_a_row_is_built_with_is_part_of_its_shape() {
    // A row built while its network was still connecting cannot be tapped; when the tap becomes possible the row must
    // be built again, or it would stay dead for as long as the page lives. The same holds for the spinner and the icon.
    let plain = RowData::new("k", "T", "H");
    assert_ne!(plain.shape(), plain.clone().clickable().shape());
    assert_ne!(plain.shape(), plain.clone().busy(true).shape());
    assert_ne!(plain.shape(), plain.clone().icon("wifi").shape());
    // Everything else follows the data without a rebuild.
    assert_eq!(
        plain.shape(),
        plain.clone().selected(true).enabled(false).shape()
    );
}

// ---- the radio ---------------------------------------------------------------------------------------------------

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::a11y::{Role, States};

use crate::pages::connectivity::test_support::{Driver, find_all};

#[test]
fn a_radio_is_part_of_the_shape_and_its_state_follows_the_data() {
    let radio = |selected: bool, enabled: bool| Trail::Radio {
        id: "default",
        name: "Use as default",
        selected,
        enabled,
    };
    let on = RowData::new("k", "T", "H").trail(radio(true, false));
    let off = RowData::new("k", "T", "H").trail(radio(false, true));
    assert_eq!(on.shape(), off.shape(), "a flipped radio is not rebuilt");
    let toggle = RowData::new("k", "T", "H").trail(Trail::Toggle {
        id: "default",
        on: true,
        enabled: true,
    });
    assert_ne!(on.shape(), toggle.shape());
}

#[test]
fn a_radio_in_a_row_selects_on_a_tap_and_ignores_a_tap_when_it_is_on() {
    let (window, page) = crate::testing::context(800.0, 400.0);
    let rows: Prop<Vec<RowData>> = Prop::new(vec![
        RowData::new("a", "First", "").trail(Trail::Radio {
            id: "pick",
            name: "Use as default",
            selected: true,
            enabled: false,
        }),
        RowData::new("b", "Second", "").trail(Trail::Radio {
            id: "pick",
            name: "Use as default",
            selected: false,
            enabled: true,
        }),
    ]);
    let seen: Rc<RefCell<Vec<(String, Act)>>> = Rc::default();
    let act: ActHandler = {
        let seen = seen.clone();
        Rc::new(move |key, act| seen.borrow_mut().push((key.to_owned(), act)))
    };
    let list = RowList::build(&Kit::new(&page), rows.read_only(), act);
    window.content_item().add_child(&list);
    list.width.set(700.0);
    let driver = Driver::new(window);
    driver.frame();
    let radios = find_all(&list, "Use as default");
    assert_eq!(radios.len(), 2);
    for radio in &radios {
        assert_eq!(radio.accessible().role.get_untracked(), Role::RadioButton);
    }
    let checked = |item: &hypertk::Item| {
        item.accessible()
            .states
            .get_untracked()
            .contains(States::CHECKED)
    };
    assert!(checked(&radios[0]) && !checked(&radios[1]));
    // The one that is on does nothing; the other reports its row.
    driver.click(&radios[0]);
    assert!(seen.borrow().is_empty());
    driver.click(&radios[1]);
    assert_eq!(*seen.borrow(), [("b".to_owned(), Act::Button("pick"))]);
    // The data moves the selection: the same items, flipped.
    rows.set(vec![
        RowData::new("a", "First", "").trail(Trail::Radio {
            id: "pick",
            name: "Use as default",
            selected: false,
            enabled: true,
        }),
        RowData::new("b", "Second", "").trail(Trail::Radio {
            id: "pick",
            name: "Use as default",
            selected: true,
            enabled: false,
        }),
    ]);
    driver.frame();
    let radios_now = find_all(&list, "Use as default");
    assert_eq!(radios_now[0], radios[0], "not rebuilt");
    assert!(!checked(&radios_now[0]) && checked(&radios_now[1]));
}
