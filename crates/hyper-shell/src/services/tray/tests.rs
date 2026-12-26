// hyper-shell, no QML counterpart: the tests of the SystemTray adapter: headless requests, and the watcher and host on
// a private session bus with a fake item written from the StatusNotifierItem specification
// (`org.kde.StatusNotifierItem`: `Id`, `Title`, `Status`, `IconName`, `ToolTip` `(sa(iiay)ss)`, `ItemIsMenu`, `Menu`;
// `Activate(ii)`, `SecondaryActivate(ii)`, `Scroll(is)`) registering with `RegisterStatusNotifierItem`.

use std::collections::HashMap;

use hypertk_dbus::zvariant::{
    Array, Dict, OwnedObjectPath, OwnedValue, Signature, StructureBuilder, Value,
};

use super::*;
use crate::services::fakes::{CallLog, fake_service, private_bus, run, until};

#[test]
fn a_headless_adapter_records_its_requests() {
    let tray = SystemTray::headless();
    tray.activate(":1.5/StatusNotifierItem");
    tray.secondary_activate(":1.5/StatusNotifierItem");
    tray.scroll(":1.5/StatusNotifierItem", -120, false);
    assert!(tray.menu(":1.5/StatusNotifierItem").is_none());
    assert_eq!(
        tray.recorded(),
        [
            "activate :1.5/StatusNotifierItem",
            "secondary :1.5/StatusNotifierItem",
            "scroll :1.5/StatusNotifierItem -120 false"
        ]
    );
    let menu = TrayMenu::headless(Vec::new());
    menu.trigger(3);
    let _ = menu.submenu(4);
    assert_eq!(menu.recorded(), ["trigger 3", "submenu 4"]);
}

#[test]
fn menu_entries_map_to_trayitems_numbers() {
    let check = MenuItem {
        id: 4,
        label: "_Mute".into(),
        toggle_type: ToggleType::Checkmark,
        toggle_state: ToggleState::On,
        ..MenuItem::default()
    };
    let entry = TrayMenuEntry::from_service(&check);
    assert_eq!((entry.button_type, entry.check_state), (1, 2));
    assert_eq!(entry.text, "_Mute");
    let radio = MenuItem {
        toggle_type: ToggleType::Radio,
        ..MenuItem::default()
    };
    assert_eq!(TrayMenuEntry::from_service(&radio).check_state, 1);
    let separator = MenuItem {
        kind: MenuItemKind::Separator,
        ..MenuItem::default()
    };
    assert!(TrayMenuEntry::from_service(&separator).is_separator);
    let named = MenuItem {
        icon_name: "document-open".into(),
        children: vec![7],
        ..MenuItem::default()
    };
    let entry = TrayMenuEntry::from_service(&named);
    assert_eq!(entry.icon, Some(ImageSource::Icon("document-open".into())));
    assert!(entry.has_children);
}

type Pixmaps = Vec<(i32, i32, Vec<u8>)>;

struct FakeItem {
    log: CallLog,
    menu: &'static str,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl FakeItem {
    fn activate(&self, x: i32, y: i32) {
        self.log.push(format!("Activate({x}, {y})"));
    }

    fn secondary_activate(&self, x: i32, y: i32) {
        self.log.push(format!("SecondaryActivate({x}, {y})"));
    }

    fn scroll(&self, delta: i32, orientation: String) {
        self.log.push(format!("Scroll({delta}, {orientation})"));
    }

    #[zbus(property)]
    fn category(&self) -> String {
        "ApplicationStatus".into()
    }

    #[zbus(property)]
    fn id(&self) -> String {
        "fake-app".into()
    }

    #[zbus(property)]
    fn title(&self) -> String {
        "Fake App".into()
    }

    #[zbus(property)]
    fn status(&self) -> String {
        "Active".into()
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(self.menu).unwrap()
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn icon_name(&self) -> String {
        "fake-app-symbolic".into()
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Pixmaps {
        Vec::new()
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> Pixmaps {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Pixmaps {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_movie_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Pixmaps, String, String) {
        (
            String::new(),
            Vec::new(),
            "Fake tooltip".into(),
            String::new(),
        )
    }
}

#[test]
fn a_registered_item_is_listed_and_its_methods_reach_it() {
    let Some(session) = private_bus("tray") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = crate::core::nm_connections::test_support::event_loop();
    let log = CallLog::default();
    let item = fake_service(&session, None, |connection| {
        connection
            .object_server()
            .at(
                "/StatusNotifierItem",
                FakeItem {
                    log: log.clone(),
                    menu: "/NO_DBUSMENU",
                },
            )
            .unwrap();
    });
    let service = item.unique_name().unwrap().to_string();
    let tray = SystemTray::headless();
    let listed = run(&event_loop, async {
        let bus = session.connect().await.unwrap();
        SystemTray::start(Rc::downgrade(&tray), &bus).await;
        let register = {
            let (item, service) = (item.clone(), service.clone());
            std::thread::spawn(move || {
                item.call_method(
                    Some("org.kde.StatusNotifierWatcher"),
                    "/StatusNotifierWatcher",
                    Some("org.kde.StatusNotifierWatcher"),
                    "RegisterStatusNotifierItem",
                    &(service,),
                )
                .map(drop)
            })
        };
        until(|| register.is_finished()).await;
        register.join().unwrap().expect("the registration");
        until(|| !tray.items.get().is_empty()).await;
        let listed = tray.items.get()[0].clone();
        tray.activate(&listed.key);
        tray.secondary_activate(&listed.key);
        tray.scroll(&listed.key, 120, true);
        until(|| log.all().len() >= 3).await;
        listed
    });
    assert_eq!(listed.key, format!("{service}/StatusNotifierItem"));
    assert_eq!(listed.id, "fake-app");
    assert_eq!(listed.title, "Fake App");
    assert_eq!(listed.status, 1);
    assert_eq!(
        listed.icon,
        Some(ImageSource::Icon("fake-app-symbolic".into()))
    );
    assert_eq!(listed.tooltip_title, "Fake tooltip");
    assert!(!listed.only_menu && !listed.has_menu);
    assert!(tray.menu(&listed.key).is_none());
    assert_eq!(
        log.all(),
        [
            "Activate(0, 0)",
            "SecondaryActivate(0, 0)",
            "Scroll(120, horizontal)"
        ]
    );
}

/// A menu written from the dbusmenu interface description: `GetLayout(i parentId, i recursionDepth, as propertyNames) →
/// (u revision, (ia{sv}av))`, `AboutToShow(i) → b`, `Event(i, s, v, u)`; item properties `label`, `type`, `visible`,
/// `toggle-type`, `toggle-state`, defaults where absent.
struct FakeMenu {
    log: CallLog,
}

type Layout = (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>));

/// The `(ia{sv}av)` of a childless item, as a value of an `av`.
fn child(id: i32, props: Vec<(&str, Value<'static>)>) -> OwnedValue {
    let mut dict = Dict::new(&Signature::Str, &Signature::Variant);
    for (name, value) in props {
        dict.add(name, Value::Value(Box::new(value))).unwrap();
    }
    OwnedValue::try_from(Value::Structure(
        StructureBuilder::new()
            .add_field(id)
            .append_field(Value::Dict(dict))
            .append_field(Value::Array(Array::new(&Signature::Variant)))
            .build()
            .unwrap(),
    ))
    .unwrap()
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl FakeMenu {
    fn get_layout(
        &self,
        parent_id: i32,
        _recursion_depth: i32,
        _property_names: Vec<String>,
    ) -> Layout {
        self.log.push(format!("GetLayout({parent_id})"));
        let children = vec![
            child(1, vec![("label", Value::from("_Open"))]),
            child(2, vec![("type", Value::from("separator"))]),
            child(
                3,
                vec![
                    ("label", Value::from("Mute")),
                    ("toggle-type", Value::from("checkmark")),
                    ("toggle-state", Value::from(1i32)),
                ],
            ),
            child(
                4,
                vec![
                    ("label", Value::from("Hidden")),
                    ("visible", Value::from(false)),
                ],
            ),
        ];
        (1, (0, HashMap::new(), children))
    }

    fn about_to_show(&self, id: i32) -> bool {
        self.log.push(format!("AboutToShow({id})"));
        false
    }

    fn event(&self, id: i32, event_id: String, _data: OwnedValue, _timestamp: u32) {
        self.log.push(format!("Event({id}, {event_id})"));
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> String {
        "normal".into()
    }
}

#[test]
fn an_items_menu_is_opened_and_its_entries_run() {
    let Some(session) = private_bus("traymenu") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = crate::core::nm_connections::test_support::event_loop();
    let log = CallLog::default();
    let item = fake_service(&session, None, |connection| {
        let server = connection.object_server();
        server
            .at(
                "/StatusNotifierItem",
                FakeItem {
                    log: log.clone(),
                    menu: "/MenuBar",
                },
            )
            .unwrap();
        server
            .at("/MenuBar", FakeMenu { log: log.clone() })
            .unwrap();
    });
    let service = item.unique_name().unwrap().to_string();
    let tray = SystemTray::headless();
    let entries = run(&event_loop, async {
        let bus = session.connect().await.unwrap();
        SystemTray::start(Rc::downgrade(&tray), &bus).await;
        let register = {
            let (item, service) = (item.clone(), service.clone());
            std::thread::spawn(move || {
                item.call_method(
                    Some("org.kde.StatusNotifierWatcher"),
                    "/StatusNotifierWatcher",
                    Some("org.kde.StatusNotifierWatcher"),
                    "RegisterStatusNotifierItem",
                    &(service,),
                )
                .map(drop)
            })
        };
        until(|| register.is_finished()).await;
        register.join().unwrap().expect("the registration");
        until(|| tray.items.get().first().is_some_and(|item| item.has_menu)).await;
        let key = tray.items.get()[0].key.clone();
        let menu = tray.menu(&key).expect("the item's menu");
        until(|| menu.loaded.get() && menu.entries.get().len() == 3).await;
        menu.trigger(1);
        until(|| log.contains("Event(1, clicked)")).await;
        menu.entries.get()
    });
    // The hidden entry is left out; the mnemonic is kept as given; a checked check box is 2.
    assert_eq!(entries.len(), 3);
    assert_eq!(
        (entries[0].id, entries[0].text.as_str(), entries[0].enabled),
        (1, "_Open", true)
    );
    assert!(entries[1].is_separator);
    assert_eq!((entries[2].button_type, entries[2].check_state), (1, 2));
    assert!(log.contains("AboutToShow(0)"));
    assert!(log.all().iter().any(|call| call.starts_with("GetLayout(")));
}
