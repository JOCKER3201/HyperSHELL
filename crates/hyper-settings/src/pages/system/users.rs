// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/UsersTab.qml
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: GNOME Settings' Users for the current user only (docs/SETTINGS.md section 5.12): the picture and the real
// name through AccountsService (zbus on the system bus, no interactive authorisation, so nothing prompts), the user
// name and account type as facts (the language is on Region and language), and a note that passwords and other users need administrator rights. The
// picture is drawn as DMS draws avatars (a circle with the image over a glyph); DMS's own user list is not ported.
//
// Owner: settings-system.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use hypertk::core::geom::Size;
use hypertk::dconf::Variant;
use hypertk::image::ImageSource;
use hypertk::{ClippingRectangle, Image, Item, Memo, Prop, Row};
use hypertk_dbus::Subscription;

use crate::controls::{ButtonStyle, Control, ControlKind, FileKind, Kit, Placement};
use crate::data::{BoundValue, KeyKind, KeyRef, PropSource, StoreError, WriteFn};
use crate::host::LocalDateTime;
use crate::page::{Availability, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::pages::system::region::{CLOCK_FORMAT_KEY, format_clock};
use crate::pages::system::support::{constant, own_key_info, state_of};
use crate::style;
use crate::theme::roles;

pub mod accounts;
#[cfg(test)]
pub(crate) mod fake_accounts;
pub mod zone;

use accounts::{Accounts, UserRecord, error_text};
use zone::Zone;

/// The note under the details (docs/SETTINGS.md section 5.12).
pub const ADMIN_NOTE: &str =
    "Changing passwords and managing other users needs administrator rights.";

/// Why Automatic login cannot be changed here (docs/SETTINGS.md section 5.12).
pub const AUTOMATIC_LOGIN_NOTE: &str =
    "Changing automatic login needs administrator rights and a display manager that supports it.";

/// The page `users`.
pub fn page() -> PageSpec {
    PageSpec::new("users", "users", "Users", "account_circle")
        .hint("Name, picture")
        .keywords(&[
            "account",
            "user",
            "profile",
            "picture",
            "avatar",
            "photo",
            "name",
            "real name",
            "full name",
            "password",
        ])
        .section(SectionSpec::new(
            "Your account",
            vec![
                RowSpec::custom("users/picture", "Picture", &[], build_picture)
                    .icon("account_circle")
                    .available(availability),
                RowSpec::source("users/name", "Name", name_source)
                    .icon("badge")
                    .control(ControlKind::Text {
                        placeholder: "Full name".to_owned(),
                    })
                    .available(availability),
            ],
        ))
        .section(SectionSpec::new(
            "Details",
            vec![
                RowSpec::info("users/user-name", "User name", user_name_text).icon("person"),
                RowSpec::info("users/account-type", "Account type", account_type_text)
                    .icon("admin_panel_settings"),
                RowSpec::info("users/last-login", "Last login", last_login_text).icon("history"),
                RowSpec::info(
                    "users/automatic-login",
                    "Automatic login",
                    automatic_login_text,
                )
                .icon("login")
                .read_only(AUTOMATIC_LOGIN_NOTE),
                RowSpec::note("users/password", ADMIN_NOTE),
            ],
        ))
}

// ---------------------------------------------------------------------------------------------------------------------
// The state of the page: the connection to AccountsService and what it said

/// What the rows show; made when the page first shows, dropped with the window.
pub struct UserState {
    availability: Prop<Availability>,
    record: Prop<UserRecord>,
    real_name: Prop<Variant>,
    writable: Prop<bool>,
    accounts: RefCell<Option<Rc<Accounts>>>,
    subscription: RefCell<Option<Subscription>>,
    started: Cell<bool>,
}

impl UserState {
    fn new() -> UserState {
        UserState {
            availability: Prop::new(Availability::Unavailable(
                "Connecting to AccountsService".to_owned(),
            )),
            record: Prop::new(UserRecord::default()),
            real_name: Prop::new(Variant::String(String::new())),
            writable: Prop::new(false),
            accounts: RefCell::new(None),
            subscription: RefCell::new(None),
            started: Cell::new(false),
        }
    }

    /// Shows a record.
    fn apply(&self, record: UserRecord) {
        self.real_name
            .set(Variant::String(record.real_name.clone()));
        self.record.set(record);
    }

    /// Says why nothing can be edited.
    fn unavailable(&self, reason: String) {
        self.writable.set(false);
        self.availability.set(Availability::Unavailable(reason));
    }

    /// The record now (tests).
    pub fn record(&self) -> UserRecord {
        self.record.get_untracked()
    }

    /// The availability now (tests).
    pub fn availability(&self) -> Availability {
        self.availability.get_untracked()
    }
}

/// The state of a page context, connecting on the first request.
pub fn user_state(context: &Rc<PageContext>) -> Rc<UserState> {
    let state = state_of(context, UserState::new);
    if !state.started.replace(true) {
        let services = context.services.clone();
        let task = state.clone();
        context
            .services
            .spawn(async move { connect(&services, &task).await });
    }
    state
}

/// Connects to AccountsService for the session's user and keeps the state current.
pub async fn connect(services: &Rc<crate::services::Services>, state: &Rc<UserState>) {
    let Some(user) = services.config().user.clone() else {
        state.unavailable("The name of the session's user is unknown".to_owned());
        return;
    };
    let bus = match services.system_bus().await {
        Ok(bus) => bus,
        Err(error) => {
            state.unavailable(error_text(&error));
            return;
        }
    };
    match Accounts::connect(&bus, &user).await {
        Ok(accounts) => {
            let accounts = Rc::new(accounts);
            state.apply(accounts.record());
            let follow = state.clone();
            *state.subscription.borrow_mut() =
                Some(accounts.subscribe(move |record| follow.apply(record)));
            *state.accounts.borrow_mut() = Some(accounts);
            state.writable.set(true);
            state.availability.set(Availability::Available);
        }
        Err(error) => state.unavailable(error_text(&error)),
    }
}

fn availability(context: &Rc<PageContext>) -> Memo<Availability> {
    user_state(context).availability.read_only()
}

// ---------------------------------------------------------------------------------------------------------------------
// The rows

fn name_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let state = user_state(context);
    let write: WriteFn = {
        let (state, overlay, services) = (
            state.clone(),
            context.overlay.clone(),
            context.services.clone(),
        );
        Rc::new(move |value: &Variant| {
            let name = value.as_str().unwrap_or_default().trim().to_owned();
            let Some(accounts) = state.accounts.borrow().clone() else {
                return Err(StoreError::NotWritable("users/name".to_owned()));
            };
            let (state, overlay) = (state.clone(), overlay.clone());
            services.spawn(async move {
                if let Err(error) = accounts.set_real_name(&name).await {
                    overlay.snackbar(&format!(
                        "Could not change the name: {}",
                        error_text(&error)
                    ));
                    // Show what the service still has.
                    state.apply(accounts.record());
                }
            });
            Ok(())
        })
    };
    let info = own_key_info(
        "users/name",
        "s",
        Variant::String(String::new()),
        KeyKind::String,
    );
    Some(BoundValue::new(PropSource::new(
        info,
        state.real_name.clone(),
        state.writable.clone(),
        write,
    )))
}

/// The user name: the service's, else the session's.
fn user_name_text(context: &Rc<PageContext>) -> Memo<String> {
    let record = user_state(context).record.clone();
    let session = context.services.config().user.clone().unwrap_or_default();
    Memo::new(move || {
        let name = record.get().user_name;
        if name.is_empty() {
            session.clone()
        } else {
            name
        }
    })
}

fn account_type_text(context: &Rc<PageContext>) -> Memo<String> {
    let record = user_state(context).record.clone();
    let available = user_state(context).availability.clone();
    Memo::new(move || match available.get() {
        Availability::Available => record.get().account_type_text().to_owned(),
        Availability::Unavailable(_) => "Unknown".to_owned(),
    })
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's `days_from_civil`, public domain).
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let year = i64::from(year) - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month = i64::from(month);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The civil date of days since 1970-01-01 (`civil_from_days`).
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * shifted_month + 2) / 5 + 1) as u32;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year as i32, month, day)
}

/// The offset from UTC (seconds east) in force now, from what the shell's clock says: its local time against
/// `now_epoch_secs`, taken to the nearest quarter of an hour. It stands in for the time zone database when the system
/// has none (no `/etc/localtime`, no `$TZ` the database knows).
pub fn offset_in_force(now_epoch_secs: i64, now_local: &LocalDateTime) -> i32 {
    let local_now = days_from_civil(now_local.year, now_local.month, now_local.day) * 86_400
        + i64::from(now_local.hour) * 3600
        + i64::from(now_local.minute) * 60;
    let offset = local_now - (now_epoch_secs - now_epoch_secs.rem_euclid(60));
    ((offset + 450).div_euclid(900) * 900) as i32
}

/// The offset from UTC (seconds east) that holds at the moment `epoch_secs`: the time zone database's answer for that
/// moment, so a login from before a change of daylight saving time is shown as it was then; without a database the
/// offset in force now.
pub fn offset_for(
    zone: Option<&Zone>,
    epoch_secs: i64,
    now_epoch_secs: i64,
    now_local: &LocalDateTime,
) -> i32 {
    zone.map_or_else(
        || offset_in_force(now_epoch_secs, now_local),
        |zone| zone.offset_at(epoch_secs),
    )
}

/// The local date and time of a moment at an offset from UTC (seconds east).
pub fn local_time_of(epoch_secs: i64, offset_secs: i32) -> LocalDateTime {
    let local = epoch_secs + i64::from(offset_secs);
    let days = local.div_euclid(86_400);
    let seconds = local.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    LocalDateTime {
        year,
        month,
        day,
        // 1970-01-01 was a Thursday.
        weekday: (days + 4).rem_euclid(7) as u32,
        hour: (seconds / 3600) as u32,
        minute: (seconds % 3600 / 60) as u32,
    }
}

/// The seconds since the epoch now.
fn epoch_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

/// The text of the last login: `Never`, or the local date and time (at the offset that held then) in the clock format
/// of the Date and time page.
pub fn last_login_line(login_time: i64, offset_secs: i32, twelve_hour: bool) -> String {
    if login_time <= 0 {
        return "Never".to_owned();
    }
    format_clock(&local_time_of(login_time, offset_secs), twelve_hour)
}

fn last_login_text(context: &Rc<PageContext>) -> Memo<String> {
    let state = user_state(context);
    let (record, available) = (state.record.clone(), state.availability.clone());
    let clock = context.clock.clone();
    let format = context.store.value(&KeyRef::new(CLOCK_FORMAT_KEY));
    // The time zone database, read once per window.
    let zone: Rc<Option<Zone>> = state_of(context, || Zone::load(&context.services));
    Memo::new(move || match available.get() {
        Availability::Available => {
            let twelve_hour = format
                .as_ref()
                .is_some_and(|key| key.value().get().as_str() == Some("12h"));
            let login = record.get().login_time;
            let offset = offset_for(zone.as_ref().as_ref(), login, epoch_now(), &clock.get());
            last_login_line(login, offset, twelve_hour)
        }
        Availability::Unavailable(_) => "Unknown".to_owned(),
    })
}

fn automatic_login_text(context: &Rc<PageContext>) -> Memo<String> {
    let state = user_state(context);
    let (record, available) = (state.record.clone(), state.availability.clone());
    Memo::new(move || match available.get() {
        Availability::Available if record.get().automatic_login => "On".to_owned(),
        Availability::Available => "Off".to_owned(),
        Availability::Unavailable(_) => "Unknown".to_owned(),
    })
}

// ---------------------------------------------------------------------------------------------------------------------
// The picture

struct PictureControl {
    item: Item,
    text: Memo<String>,
    /// The two buttons: `change` and `remove`.
    parts: Vec<(&'static str, Item)>,
}

impl Control for PictureControl {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Trailing
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        self.parts.clone()
    }
}

/// The avatar (DMS draws avatars as circles): the picture over a glyph that shows until the image is there.
fn avatar(context: &Rc<PageContext>, picture: Memo<String>) -> Item {
    let side = style::USER_AVATAR_SIZE;
    let size = context.style.px(side);
    let circle = ClippingRectangle::new();
    {
        let (width, height, radius) = (size.clone(), size.clone(), size.clone());
        circle.item.width.bind(move || width.get());
        circle.item.height.bind(move || height.get());
        circle.radius.bind(move || radius.get() / 2.0);
    }
    {
        let color = context.theme.color(roles::SURFACE_CONTAINER_HIGHEST);
        circle.color.bind(move || color.get());
    }
    let kit = Kit::new(context);
    let glyph = kit.icon(
        constant("account_circle".to_owned()),
        side * 0.6,
        roles::ON_SURFACE_VARIANT,
    );
    circle.item.add_child(&glyph);
    glyph.anchors().center_in(Some(&circle.item));
    let image = Image::new();
    circle.item.add_child(&image);
    image.anchors().fill(Some(&circle.item));
    image
        .fill_mode
        .set(hypertk::scene::FillMode::PreserveAspectCrop);
    {
        let size = size.clone();
        image
            .source_size
            .bind(move || Some(Size::new(size.get() * 2.0, size.get() * 2.0)));
    }
    {
        let picture = picture.clone();
        image.source.bind(move || {
            let path = picture.get();
            (!path.is_empty()).then(|| ImageSource::Path(PathBuf::from(path)))
        });
    }
    {
        let status = image.status.clone();
        let shown = Memo::new(move || status.get() == hypertk::ImageStatus::Ready);
        image.visible.bind(move || shown.get());
    }
    circle.item.clone()
}

fn build_picture(context: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = user_state(context);
    let kit = Kit::new(context);
    let picture = {
        let record = state.record.clone();
        Memo::new(move || record.get().icon_file)
    };
    let row = Row::new();
    row.spacing.set(context.style.px_now(style::SPACING_M));
    row.add_child(avatar(context, picture.clone()));
    let enabled = {
        let availability = state.availability.clone();
        Memo::new(move || availability.get() == Availability::Available)
    };
    let change = {
        let (state, context) = (state.clone(), context.clone());
        kit.button(
            constant("Change picture".to_owned()),
            Some("image"),
            ButtonStyle::Tonal,
            enabled.clone(),
            Rc::new(move || {
                let (state, context) = (state.clone(), context.clone());
                let start = context.services.config().pictures_dir.clone();
                let overlay = context.overlay.clone();
                overlay.choose_file(
                    "Choose a picture",
                    FileKind::Image,
                    start,
                    Box::new(move |path| {
                        if let Some(path) = path {
                            set_picture(&context, &state, &path.to_string_lossy());
                        }
                    }),
                );
            }),
        )
    };
    row.add_child(&change);
    let has_picture = {
        let picture = picture.clone();
        Memo::new(move || !picture.get().is_empty())
    };
    let remove = {
        let (state, context) = (state.clone(), context.clone());
        let enabled = {
            let (enabled, has_picture) = (enabled.clone(), has_picture.clone());
            Memo::new(move || enabled.get() && has_picture.get())
        };
        kit.button(
            constant("Remove".to_owned()),
            Some("delete"),
            ButtonStyle::Text,
            enabled,
            Rc::new(move || set_picture(&context, &state, "")),
        )
    };
    row.add_child(&remove);
    let text = Memo::new(move || {
        if has_picture.get() {
            "Picture set"
        } else {
            "No picture"
        }
        .to_owned()
    });
    Rc::new(PictureControl {
        item: row.item.clone(),
        text,
        parts: vec![("change", change), ("remove", remove)],
    })
}

/// Sets or (with `""`) removes the picture; the snackbar says what went wrong.
fn set_picture(context: &Rc<PageContext>, state: &Rc<UserState>, path: &str) {
    let Some(accounts) = state.accounts.borrow().clone() else {
        context.overlay.snackbar("AccountsService is not available");
        return;
    };
    let (overlay, path) = (context.overlay.clone(), path.to_owned());
    context.services.spawn(async move {
        if let Err(error) = accounts.set_icon_file(&path).await {
            overlay.snackbar(&format!(
                "Could not change the picture: {}",
                error_text(&error)
            ));
        }
    });
}

#[cfg(test)]
mod tests;
