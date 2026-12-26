// hyper-shell, no QML counterpart: a fixture StatusNotifierItem for `cargo xtask compare`'s tray scene.
//
//! `cargo xtask fixture-tray-item` (run by the compare task inside the rig, on the rig's private session bus): owns
//! `org.kde.StatusNotifierItem-<pid>-1`, serves `/StatusNotifierItem` with a 22 px solid magenta `IconPixmap` (no
//! icon name, so no icon theme is involved) and no menu, registers with `org.kde.StatusNotifierWatcher` (retried
//! until a shell's watcher answers, at most 60 s) and serves until it is stopped. Written from the
//! StatusNotifierItem specification (freedesktop.org's draft as KDE publishes it), as the shell's rig tests' fake
//! item is.

use std::time::{Duration, Instant};

use zbus::blocking::connection;
use zbus::interface;
use zbus::zvariant::OwnedObjectPath;

/// The item's object path.
pub const ITEM_PATH: &str = "/StatusNotifierItem";
/// The icon's side in pixels.
pub const ICON_SIZE: i32 = 22;

/// The item's icon: `ICON_SIZE`² pixels of one ARGB32 colour in network byte order.
pub fn pixmap(argb: [u8; 4]) -> Vec<(i32, i32, Vec<u8>)> {
    let pixels = (ICON_SIZE * ICON_SIZE) as usize;
    vec![(ICON_SIZE, ICON_SIZE, argb.repeat(pixels))]
}

struct Item;

#[interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> String {
        "ApplicationStatus".to_owned()
    }

    #[zbus(property)]
    fn id(&self) -> String {
        "rig-tray-item".to_owned()
    }

    #[zbus(property)]
    fn title(&self) -> String {
        "Rig Tray Item".to_owned()
    }

    #[zbus(property)]
    fn status(&self) -> String {
        "Active".to_owned()
    }

    #[zbus(property)]
    fn icon_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        pixmap([255, 255, 0, 255])
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from("/NO_DBUSMENU").expect("a valid path")
    }

    fn activate(&self, _x: i32, _y: i32) {}

    fn secondary_activate(&self, _x: i32, _y: i32) {}
}

/// Runs the item until the process is stopped.
pub fn run() -> Result<(), String> {
    let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    let connection = connection::Builder::session()
        .and_then(|builder| builder.name(name.as_str()))
        .and_then(|builder| builder.serve_at(ITEM_PATH, Item))
        .and_then(|builder| builder.build())
        .map_err(|error| format!("the rig's bus: {error}"))?;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let reply = connection.call_method(
            Some("org.kde.StatusNotifierWatcher"),
            "/StatusNotifierWatcher",
            Some("org.kde.StatusNotifierWatcher"),
            "RegisterStatusNotifierItem",
            &(name.as_str(),),
        );
        match reply {
            Ok(_) => {
                println!("registered {name}");
                break;
            }
            Err(error) if Instant::now() >= deadline => {
                return Err(format!("no watcher took the item: {error}"));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(250)),
        }
    }
    loop {
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pixmap_is_one_colour_of_the_stated_size() {
        let icons = pixmap([255, 1, 2, 3]);
        assert_eq!(icons.len(), 1);
        let (w, h, data) = &icons[0];
        assert_eq!((*w, *h), (ICON_SIZE, ICON_SIZE));
        assert_eq!(data.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        assert!(
            data.as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [255, 1, 2, 3])
        );
    }
}
