// hyper-shell, no QML counterpart: a client of AccountsService for the current user (docs/SETTINGS.md section 5.12;
// HyperTK has no service for it): `FindUserByName`, the `org.freedesktop.Accounts.User` properties and `SetRealName`
// and `SetIconFile`. Written from AccountsService's D-Bus interface description. The calls carry no flag for
// interactive authorisation, so nothing prompts: a refusal comes back as an error to show.
//
// Owner: settings-system.

use hypertk_dbus::zvariant::ObjectPath;
use hypertk_dbus::{Bus, Error, PropertyCache, Subscription};

/// The service's bus name.
pub const SERVICE: &str = "org.freedesktop.Accounts";
/// The manager object and its interface.
pub const MANAGER_PATH: &str = "/org/freedesktop/Accounts";
pub const MANAGER_INTERFACE: &str = "org.freedesktop.Accounts";
/// A user object's interface.
pub const USER_INTERFACE: &str = "org.freedesktop.Accounts.User";

/// What the page shows of the user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserRecord {
    /// `UserName`.
    pub user_name: String,
    /// `RealName`.
    pub real_name: String,
    /// `IconFile`: the picture's path, `""` for none.
    pub icon_file: String,
    /// `AccountType`: 0 standard, 1 administrator (others kept as they come).
    pub account_type: i32,
    /// `LoginTime`: when the user last logged in, in seconds since the epoch; 0 when never.
    pub login_time: i64,
    /// `AutomaticLogin`: the display manager logs this user in without asking.
    pub automatic_login: bool,
}

impl UserRecord {
    /// The record of a loaded property cache.
    pub fn from_cache(cache: &PropertyCache) -> UserRecord {
        UserRecord {
            user_name: cache.get_as::<String>("UserName").unwrap_or_default(),
            real_name: cache.get_as::<String>("RealName").unwrap_or_default(),
            icon_file: cache.get_as::<String>("IconFile").unwrap_or_default(),
            account_type: cache.get_as::<i32>("AccountType").unwrap_or(0),
            login_time: cache.get_as::<i64>("LoginTime").unwrap_or(0),
            automatic_login: cache.get_as::<bool>("AutomaticLogin").unwrap_or(false),
        }
    }

    /// The account type in words.
    pub fn account_type_text(&self) -> &'static str {
        match self.account_type {
            0 => "Standard",
            1 => "Administrator",
            _ => "Other",
        }
    }
}

/// The current user's object.
pub struct Accounts {
    bus: Bus,
    path: String,
    cache: PropertyCache,
}

impl Accounts {
    /// Looks the user up (`FindUserByName`) and loads its properties.
    pub async fn connect(bus: &Bus, user_name: &str) -> Result<Accounts, Error> {
        let reply = bus
            .call(
                SERVICE,
                MANAGER_PATH,
                MANAGER_INTERFACE,
                "FindUserByName",
                &(user_name,),
            )
            .await?;
        let path = {
            let body = reply.body();
            let path: ObjectPath<'_> = body.deserialize()?;
            path.to_string()
        };
        let cache = PropertyCache::new(bus, SERVICE, &path, USER_INTERFACE)?;
        cache.refresh().await?;
        Ok(Accounts {
            bus: bus.clone(),
            path,
            cache,
        })
    }

    /// The user object's path.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The properties now.
    pub fn record(&self) -> UserRecord {
        UserRecord::from_cache(&self.cache)
    }

    /// Calls `callback` after each change of the user's properties.
    pub fn subscribe(&self, mut callback: impl FnMut(UserRecord) + 'static) -> Subscription {
        let cache = self.cache.clone();
        self.cache
            .subscribe(move |_| callback(UserRecord::from_cache(&cache)))
    }

    /// Sets the real name.
    pub async fn set_real_name(&self, name: &str) -> Result<(), Error> {
        self.call("SetRealName", name).await
    }

    /// Sets the picture (`""` removes it).
    pub async fn set_icon_file(&self, path: &str) -> Result<(), Error> {
        self.call("SetIconFile", path).await
    }

    async fn call(&self, method: &str, argument: &str) -> Result<(), Error> {
        self.bus
            .call(SERVICE, &self.path, USER_INTERFACE, method, &(argument,))
            .await?;
        Ok(())
    }
}

/// An error in words for the snackbar.
pub fn error_text(error: &Error) -> String {
    if error.is_no_owner() {
        return "AccountsService is not running".to_owned();
    }
    match error {
        Error::Method {
            message: Some(message),
            ..
        } if !message.is_empty() => message.clone(),
        Error::Method { name, .. } => name.clone(),
        Error::Timeout => "AccountsService did not answer".to_owned(),
        other => other.to_string(),
    }
}
