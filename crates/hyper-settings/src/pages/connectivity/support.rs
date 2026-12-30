// hyper-shell, no QML counterpart: what the connectivity pages share (docs/SETTINGS.md section 5): the registry of the
// pages' service states (one per window, dropped with the last control that uses it), the traits that stand between a
// page's logic and the window (messages, dialogs, programs), custom controls made of items, bound values for rows that
// edit a service property instead of a key, and a one-shot future that turns callbacks into `async`.
//
// Owner: settings-connectivity.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Output;
use std::rc::{Rc, Weak};
use std::task::{Context, Poll, Waker};

use hypertk::dconf::{Variant, VariantType};
use hypertk::{Item, Memo, Prop};
use hypertk_dbus::Secret;

use super::form::{FormSpec, FormValue, show_form};
use crate::controls::{Control, FileKind, Placement};
use crate::data::binding::PropSource;
use crate::data::store::StoreError;
use crate::data::{BoundValue, KeyInfo, KeyKind, KeyRef};
use crate::frame::overlay::{Overlay, PromptSpec, PromptValue};
use crate::page::PageContext;
use crate::services::Services;

// ---- the registry of page states --------------------------------------------------------------------------------

/// A page's service state: made on first use for a window, kept alive by the controls that built on it.
pub trait PageState: Any + Sized {
    /// Makes the state of this window's page context (it must not keep the context itself alive).
    fn create(page: &Rc<PageContext>) -> Rc<Self>;
}

struct StateEntry {
    page: Weak<PageContext>,
    kind: TypeId,
    state: Weak<dyn Any>,
}

thread_local! {
    static STATES: RefCell<Vec<StateEntry>> = const { RefCell::new(Vec::new()) };
}

/// The state of type `T` of a window: the one that lives, else a new one. The registry holds it weakly: it lives as
/// long as a control, a bound value or an availability follower of the window holds it, so the services it connected
/// to are dropped with the window (docs/SETTINGS.md section 9.2).
pub fn state_of<T: PageState>(page: &Rc<PageContext>) -> Rc<T> {
    let found = STATES.with(|states| {
        let mut states = states.borrow_mut();
        states.retain(|entry| entry.page.strong_count() > 0 && entry.state.strong_count() > 0);
        states
            .iter()
            .find(|entry| {
                entry.kind == TypeId::of::<T>()
                    && std::ptr::eq(entry.page.as_ptr(), Rc::as_ptr(page))
            })
            .and_then(|entry| entry.state.upgrade())
    });
    if let Some(found) = found
        && let Ok(state) = found.downcast::<T>()
    {
        return state;
    }
    let made = T::create(page);
    let erased: Rc<dyn Any> = made.clone();
    STATES.with(|states| {
        states.borrow_mut().push(StateEntry {
            page: Rc::downgrade(page),
            kind: TypeId::of::<T>(),
            state: Rc::downgrade(&erased),
        });
    });
    made
}

/// Registers `state` as the window's state of type `T` (tests: a state made on a stand-in device, which the page's own
/// `create` would not make). The registry holds it weakly: the test keeps it alive.
#[cfg(test)]
pub fn register<T: PageState>(page: &Rc<PageContext>, state: &Rc<T>) {
    let erased: Rc<dyn Any> = state.clone();
    STATES.with(|states| {
        states.borrow_mut().push(StateEntry {
            page: Rc::downgrade(page),
            kind: TypeId::of::<T>(),
            state: Rc::downgrade(&erased),
        });
    });
}

// ---- what stands between the logic and the window ---------------------------------------------------------------

/// Messages and dialogs a page's logic asks of the window.
pub trait Ui {
    /// The snackbar.
    fn toast(&self, text: &str);
    /// A confirmation dialog; `on_accept` runs on accept only.
    fn confirm(
        &self,
        title: &str,
        text: &str,
        accept: &str,
        danger: bool,
        on_accept: Box<dyn FnOnce()>,
    );
    /// A dialog with text fields; `on_done` gets the answers or `None` on Cancel.
    fn prompt(&self, spec: PromptSpec, on_done: Box<dyn FnOnce(Option<Vec<PromptValue>>)>);
    /// A dialog with text, password and choice fields; `on_done` gets the answers or `None` on Cancel.
    fn form(&self, spec: FormSpec, on_done: Box<dyn FnOnce(Option<Vec<FormValue>>)>);
    /// A file chooser; `on_done` gets the path of an existing file or `None` on Cancel.
    fn choose_file(&self, title: &str, on_done: Box<dyn FnOnce(Option<PathBuf>)>);
}

/// The window's overlay as a [`Ui`] (the page's context is held weakly: the window owns the overlay).
pub struct OverlayUi {
    overlay: Rc<Overlay>,
    page: Weak<PageContext>,
}

impl OverlayUi {
    /// The overlay of a page's window.
    pub fn new(page: &Rc<PageContext>) -> OverlayUi {
        OverlayUi {
            overlay: page.overlay.clone(),
            page: Rc::downgrade(page),
        }
    }
}

impl Ui for OverlayUi {
    fn toast(&self, text: &str) {
        self.overlay.snackbar(text);
    }

    fn confirm(
        &self,
        title: &str,
        text: &str,
        accept: &str,
        danger: bool,
        on_accept: Box<dyn FnOnce()>,
    ) {
        self.overlay.confirm(title, text, accept, danger, on_accept);
    }

    fn prompt(&self, spec: PromptSpec, on_done: Box<dyn FnOnce(Option<Vec<PromptValue>>)>) {
        self.overlay.prompt(spec, on_done);
    }

    fn form(&self, spec: FormSpec, on_done: Box<dyn FnOnce(Option<Vec<FormValue>>)>) {
        match self.page.upgrade() {
            Some(page) => show_form(&page, &self.overlay, spec, on_done),
            None => on_done(None),
        }
    }

    fn choose_file(&self, title: &str, on_done: Box<dyn FnOnce(Option<PathBuf>)>) {
        let start = self
            .page
            .upgrade()
            .and_then(|page| page.services.config().home.clone());
        self.overlay
            .choose_file(title, FileKind::Any, start, on_done);
    }
}

/// The finished run of a program.
pub type ProgramDone = Box<dyn FnOnce(io::Result<Output>)>;

/// Runs programs off the main thread (the hub's `run_program`, or a stand-in in tests).
pub trait Runner {
    /// Runs `program` with `args` and the extra environment `env`; `done` is called on the main thread.
    fn run(&self, program: &str, args: &[&str], env: &[(&str, &str)], done: ProgramDone);
}

/// The hub's runner.
pub struct ServicesRunner(pub Rc<Services>);

impl Runner for ServicesRunner {
    fn run(&self, program: &str, args: &[&str], env: &[(&str, &str)], done: ProgramDone) {
        self.0.run_program(program, args, env, done);
    }
}

/// The window's [`Ui`] of a page context.
pub fn ui_of(page: &Rc<PageContext>) -> Rc<dyn Ui> {
    Rc::new(OverlayUi::new(page))
}

/// The hub's runner of a page context.
pub fn runner_of(page: &Rc<PageContext>) -> Rc<dyn Runner> {
    Rc::new(ServicesRunner(page.services.clone()))
}

// ---- one-shot futures -------------------------------------------------------------------------------------------

struct Slot<T> {
    value: Option<T>,
    waker: Option<Waker>,
    closed: bool,
}

/// The receiving end of [`oneshot`].
pub struct Receiver<T>(Rc<RefCell<Slot<T>>>);

/// The sending end of [`oneshot`]: dropping it unanswered ends the wait with `None`.
pub struct Sender<T>(Rc<RefCell<Slot<T>>>);

/// A future that completes once with a value sent from a callback (`None` when the sender is dropped).
pub fn oneshot<T>() -> (Sender<T>, Receiver<T>) {
    let slot = Rc::new(RefCell::new(Slot {
        value: None,
        waker: None,
        closed: false,
    }));
    (Sender(slot.clone()), Receiver(slot))
}

impl<T> Sender<T> {
    /// Sends the value.
    pub fn send(self, value: T) {
        let waker = {
            let mut slot = self.0.borrow_mut();
            slot.value = Some(value);
            slot.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        let waker = {
            let mut slot = self.0.borrow_mut();
            slot.closed = true;
            slot.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Future for Receiver<T> {
    type Output = Option<T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        let mut slot = self.0.borrow_mut();
        if let Some(value) = slot.value.take() {
            return Poll::Ready(Some(value));
        }
        if slot.closed {
            return Poll::Ready(None);
        }
        slot.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// Runs a program and waits for it.
pub async fn run_async(
    runner: &dyn Runner,
    program: &str,
    args: &[&str],
    env: &[(&str, &str)],
) -> io::Result<Output> {
    let (sender, receiver) = oneshot();
    runner.run(
        program,
        args,
        env,
        Box::new(move |output| sender.send(output)),
    );
    receiver
        .await
        .unwrap_or_else(|| Err(io::Error::other("the program was dropped")))
}

/// A form, waited for.
pub async fn form_async(ui: &dyn Ui, spec: FormSpec) -> Option<Vec<FormValue>> {
    let (sender, receiver) = oneshot();
    ui.form(spec, Box::new(move |answers| sender.send(answers)));
    receiver.await.flatten()
}

/// A file chooser, waited for.
pub async fn file_async(ui: &dyn Ui, title: &str) -> Option<PathBuf> {
    let (sender, receiver) = oneshot();
    ui.choose_file(title, Box::new(move |path| sender.send(path)));
    receiver.await.flatten()
}

/// A prompt, waited for.
pub async fn prompt_async(ui: &dyn Ui, spec: PromptSpec) -> Option<Vec<PromptValue>> {
    let (sender, receiver) = oneshot();
    ui.prompt(spec, Box::new(move |answers| sender.send(answers)));
    receiver.await.flatten()
}

// ---- custom controls --------------------------------------------------------------------------------------------

/// A custom row's control: an item, where the row puts it, and a text for the layout report.
pub struct ItemControl {
    item: Item,
    placement: Placement,
    text: Memo<String>,
    part: &'static str,
    /// The list inside the holder item of [`ItemControl::list`]: the layout report's `list` part.
    list: Option<Item>,
}

impl ItemControl {
    /// A control over `item`; its value text is `text`.
    pub fn new(item: Item, placement: Placement, text: Memo<String>) -> Rc<ItemControl> {
        Rc::new(ItemControl {
            item,
            placement,
            text,
            part: "control",
            list: None,
        })
    }

    /// A list of rows that fills its row: the row's own padding and its (empty) title are not drawn around it, the
    /// list's top is the row's top, its edges the row's edges and its height the row's (the row lays its control out
    /// under its title with the padding of a row of values, which a list of rows has no use for). Its value text is
    /// empty and the layout report names it the `list` part.
    pub fn list(page: &Rc<PageContext>, list: Item) -> Rc<ItemControl> {
        let holder = Item::new();
        holder.add_child(&list);
        {
            let x = holder.x.clone();
            list.x.bind({
                let x = x.clone();
                move || -x.get()
            });
            let width = holder.width.clone();
            list.width.bind(move || width.get() + 2.0 * x.get());
        }
        {
            let y = holder.y.clone();
            list.y.bind(move || -y.get());
        }
        {
            // The row adds its padding under what the control takes.
            let (y, height, pad) = (
                holder.y.clone(),
                list.height.clone(),
                page.style.px(crate::style::ROW_PADDING_V),
            );
            holder
                .implicit_height
                .bind(move || (height.get() - y.get() - pad.get()).max(0.0));
        }
        Rc::new(ItemControl {
            item: holder,
            placement: Placement::Below,
            text: Prop::new(String::new()).read_only(),
            part: "list",
            list: Some(list),
        })
    }
}

impl Control for ItemControl {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        self.placement
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        vec![(
            self.part,
            self.list.clone().unwrap_or_else(|| self.item.clone()),
        )]
    }
}

/// Calls `changed` with whether `item` is in a window and visible, now and whenever that changes; stops when the item
/// is destroyed. The pages start and stop what only a showing page needs (scans, discovery) with it.
pub fn while_showing(item: &Item, changed: impl Fn(bool) + 'static) {
    let weak = item.downgrade();
    item.scope().effect(move || {
        let showing = weak
            .upgrade()
            .is_some_and(|item| item.window().is_some() && item.effective_visible());
        hypertk::untracked(|| changed(showing));
    });
}

// ---- bound values of services ------------------------------------------------------------------------------------

/// The key information of a value that is not a GSettings key (`id`: a path-like name no store key has).
pub fn synthetic_key(id: &str, value_type: &str, default: Variant, kind: KeyKind) -> KeyInfo {
    KeyInfo {
        key: KeyRef::owned(id.to_owned()),
        schema_id: String::new(),
        name: id.rsplit('/').next().unwrap_or(id).to_owned(),
        value_type: VariantType::new(value_type).expect("a valid GVariant type"),
        default,
        summary: String::new(),
        description: String::new(),
        range: None,
        choices: Vec::new(),
        kind,
        order: 0,
    }
}

/// A boolean service property: `value` and `writable` are followed (they read tracked state), `write` sends the change.
pub fn bool_source(
    id: &str,
    value: impl Fn() -> bool + 'static,
    writable: impl Fn() -> bool + 'static,
    write: impl Fn(bool) -> Result<(), StoreError> + 'static,
) -> BoundValue {
    let info = synthetic_key(id, "b", Variant::Boolean(false), KeyKind::Bool);
    BoundValue::new(PropSource::new(
        info,
        Prop::bound(move || Variant::Boolean(value())),
        Prop::bound(writable),
        Rc::new(move |variant| write(variant.as_bool().unwrap_or(false))),
    ))
}

/// A number in `min..=max` (shown as a fraction when the control says so).
pub fn double_source(
    id: &str,
    range: (f64, f64),
    value: impl Fn() -> f64 + 'static,
    writable: impl Fn() -> bool + 'static,
    write: impl Fn(f64) -> Result<(), StoreError> + 'static,
) -> BoundValue {
    let mut info = synthetic_key(
        id,
        "d",
        Variant::Double(range.0),
        KeyKind::Double {
            min: range.0,
            max: range.1,
            ranged: true,
        },
    );
    info.range = Some((Variant::Double(range.0), Variant::Double(range.1)));
    BoundValue::new(PropSource::new(
        info,
        Prop::bound(move || Variant::Double(value())),
        Prop::bound(writable),
        Rc::new(move |variant| write(variant.as_f64().unwrap_or(range.0))),
    ))
}

/// A password (never shown, logged or reported): the write gets it as a [`Secret`] copied straight from the control's
/// value, without an intermediate `String` of this page's own.
pub fn secret_source(
    id: &str,
    writable: impl Fn() -> bool + 'static,
    write: impl Fn(Secret) -> Result<(), StoreError> + 'static,
) -> BoundValue {
    let info = synthetic_key(id, "s", Variant::String(String::new()), KeyKind::String);
    BoundValue::new(PropSource::secret(
        info,
        Prop::bound(|| Variant::String(String::new())),
        Prop::bound(writable),
        Rc::new(move |variant| write(Secret::copy_from(variant.as_str().unwrap_or_default()))),
    ))
}

/// A text; `secret`: a password (never shown, logged or reported).
pub fn string_source(
    id: &str,
    secret: bool,
    value: impl Fn() -> String + 'static,
    writable: impl Fn() -> bool + 'static,
    write: impl Fn(String) -> Result<(), StoreError> + 'static,
) -> BoundValue {
    let info = synthetic_key(id, "s", Variant::String(String::new()), KeyKind::String);
    let value = Prop::bound(move || Variant::String(value()));
    let writable = Prop::bound(writable);
    let write: crate::data::WriteFn =
        Rc::new(move |variant| write(variant.as_str().unwrap_or_default().to_owned()));
    BoundValue::new(if secret {
        PropSource::secret(info, value, writable, write)
    } else {
        PropSource::new(info, value, writable, write)
    })
}

/// An IO error as the sentence the snackbar shows.
pub fn describe(error: &dyn std::fmt::Display) -> String {
    let text = error.to_string();
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => text,
    }
}

#[cfg(test)]
mod tests;
