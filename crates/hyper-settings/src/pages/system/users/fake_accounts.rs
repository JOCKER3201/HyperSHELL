// hyper-shell, no QML counterpart: a fake AccountsService for the Users page's tests, written from AccountsService's
// D-Bus interface description (`FindUserByName`, the `org.freedesktop.Accounts.User` properties, `SetRealName`,
// `SetIconFile`). The unit tests serve it on a private bus; the rig test (`#[path]`-included there) on the rig's bus.
// The real AccountsService is never touched.
//
// Owner: settings-system.

#![allow(dead_code, reason = "each test binary uses part of it")]

use std::sync::{Arc, Mutex};

use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedObjectPath;

/// The bus name of the service.
pub const SERVICE: &str = "org.freedesktop.Accounts";
/// The manager's path.
pub const MANAGER_PATH: &str = "/org/freedesktop/Accounts";
/// The path of the fake's one user.
pub const USER_PATH: &str = "/org/freedesktop/Accounts/User1000";
/// The only user name the fake knows.
pub const USER_NAME: &str = "tester";

/// What the fake keeps of the user and of the calls it got.
#[derive(Default)]
pub struct FakeData {
    pub real_name: String,
    pub icon_file: String,
    pub calls: Vec<String>,
    /// Answer `SetRealName` with an access-denied error.
    pub refuse: bool,
    /// `LoginTime`: seconds since the epoch, 0 for never.
    pub login_time: i64,
    /// `AutomaticLogin`.
    pub automatic_login: bool,
}

/// The fake's data, shared with the test.
pub type Shared = Arc<Mutex<FakeData>>;

/// A fake user named "Test User" without a picture.
pub fn shared() -> Shared {
    Arc::new(Mutex::new(FakeData {
        real_name: "Test User".to_owned(),
        ..FakeData::default()
    }))
}

struct FakeManager {
    shared: Shared,
}

#[zbus::interface(name = "org.freedesktop.Accounts")]
impl FakeManager {
    fn find_user_by_name(&self, name: String) -> zbus::fdo::Result<OwnedObjectPath> {
        self.shared
            .lock()
            .unwrap()
            .calls
            .push(format!("FindUserByName({name})"));
        if name == USER_NAME {
            Ok(OwnedObjectPath::try_from(USER_PATH).unwrap())
        } else {
            Err(zbus::fdo::Error::Failed(format!(
                "Failed to look up user with name {name}."
            )))
        }
    }
}

struct FakeUser {
    shared: Shared,
}

#[zbus::interface(name = "org.freedesktop.Accounts.User")]
impl FakeUser {
    #[zbus(property)]
    fn user_name(&self) -> String {
        USER_NAME.to_owned()
    }

    #[zbus(property)]
    fn real_name(&self) -> String {
        self.shared.lock().unwrap().real_name.clone()
    }

    #[zbus(property)]
    fn icon_file(&self) -> String {
        self.shared.lock().unwrap().icon_file.clone()
    }

    #[zbus(property)]
    fn account_type(&self) -> i32 {
        1
    }

    #[zbus(property)]
    fn language(&self) -> String {
        "xx_YY.UTF-8".to_owned()
    }

    #[zbus(property)]
    fn login_time(&self) -> i64 {
        self.shared.lock().unwrap().login_time
    }

    #[zbus(property)]
    fn automatic_login(&self) -> bool {
        self.shared.lock().unwrap().automatic_login
    }

    async fn set_real_name(
        &self,
        name: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        {
            let mut data = self.shared.lock().unwrap();
            data.calls.push(format!("SetRealName({name})"));
            if data.refuse {
                return Err(zbus::fdo::Error::AccessDenied("Not authorized".to_owned()));
            }
            data.real_name = name;
        }
        self.real_name_changed(&emitter).await?;
        Ok(())
    }

    async fn set_icon_file(
        &self,
        path: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        {
            let mut data = self.shared.lock().unwrap();
            data.calls.push(format!("SetIconFile({path})"));
            data.icon_file = path;
        }
        self.icon_file_changed(&emitter).await?;
        Ok(())
    }
}

/// Serves the fake on a connection and takes the service's name.
pub fn serve(connection: &zbus::blocking::Connection, shared: &Shared) {
    connection
        .object_server()
        .at(
            MANAGER_PATH,
            FakeManager {
                shared: shared.clone(),
            },
        )
        .expect("the manager object");
    connection
        .object_server()
        .at(
            USER_PATH,
            FakeUser {
                shared: shared.clone(),
            },
        )
        .expect("the user object");
    connection
        .request_name(SERVICE)
        .expect("the service's name");
}
