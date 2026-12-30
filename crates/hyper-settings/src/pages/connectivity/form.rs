// hyper-shell, no QML counterpart: a dialog with several kinds of fields for the connectivity pages: text fields,
// password fields and choices shown as chips (a hidden Wi-Fi network's name, security and password; a connection's IP
// method and addresses). The overlay holds one menu or dialog at a time, so a choice cannot be a dropdown (its menu
// would close the dialog): the chips sit in the dialog itself. Passwords are `hypertk_dbus::Secret`s from the field
// to the caller; a field whose `shown_for` condition is false is hidden and answers with an empty text.
//
// Owner: settings-connectivity.

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::core::EventLoop;
use hypertk::text_input::EchoMode;
use hypertk::{Column, Flow, Item, Memo, Prop, Rectangle, TextInput};
use hypertk_dbus::Secret;

use crate::controls::ButtonStyle;
use crate::controls::parts::{Parts, checked_states, clickable};
use crate::frame::overlay::{DialogButton, DialogSpec, Overlay};
use crate::page::PageContext;
use crate::style;
use crate::theme::roles;

/// What a field edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// A text.
    Text {
        /// The initial text.
        initial: String,
        /// Placeholder text.
        placeholder: String,
    },
    /// A password (echo off; the answer is a [`Secret`]).
    Secret {
        /// Placeholder text.
        placeholder: String,
    },
    /// One of a few options.
    Choice {
        /// The options' labels.
        options: Vec<String>,
        /// The index selected first.
        initial: usize,
    },
}

/// One field of a [`FormSpec`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormField {
    /// Its label.
    pub label: String,
    /// What it edits.
    pub kind: FieldKind,
    /// Shown only while the choice field `.0` has one of the indices `.1` selected (`None`: always).
    pub shown_for: Option<(usize, Vec<usize>)>,
}

impl FormField {
    /// A text field.
    pub fn text(label: &str, initial: &str, placeholder: &str) -> FormField {
        FormField {
            label: label.to_owned(),
            kind: FieldKind::Text {
                initial: initial.to_owned(),
                placeholder: placeholder.to_owned(),
            },
            shown_for: None,
        }
    }

    /// A password field.
    pub fn secret(label: &str) -> FormField {
        FormField {
            label: label.to_owned(),
            kind: FieldKind::Secret {
                placeholder: String::new(),
            },
            shown_for: None,
        }
    }

    /// A choice among `options`.
    pub fn choice(label: &str, options: &[&str], initial: usize) -> FormField {
        FormField {
            label: label.to_owned(),
            kind: FieldKind::Choice {
                options: options.iter().map(|option| (*option).to_owned()).collect(),
                initial,
            },
            shown_for: None,
        }
    }

    /// Shown only while the choice field `choice` has one of `indices` selected.
    pub fn shown_for(mut self, choice: usize, indices: &[usize]) -> FormField {
        self.shown_for = Some((choice, indices.to_vec()));
        self
    }
}

/// A dialog with fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormSpec {
    /// The heading.
    pub title: String,
    /// A sentence under it (`""`: none).
    pub text: String,
    /// The fields in order.
    pub fields: Vec<FormField>,
    /// The accept button's label (the other is "Cancel").
    pub accept: String,
}

/// One field's answer.
pub enum FormValue {
    /// A text field's text.
    Text(String),
    /// A password field's text.
    Secret(Secret),
    /// The index of the selected option.
    Choice(usize),
}

impl FormValue {
    /// The text of a text answer (`""` for the others).
    pub fn text(&self) -> &str {
        match self {
            FormValue::Text(text) => text,
            _ => "",
        }
    }

    /// The index of a choice (0 for the others).
    pub fn choice(&self) -> usize {
        match self {
            FormValue::Choice(index) => *index,
            _ => 0,
        }
    }

    /// The secret of a password answer, `None` when it is empty or no password.
    pub fn into_secret(self) -> Option<Secret> {
        match self {
            FormValue::Secret(secret) if !secret.is_empty() => Some(secret),
            _ => None,
        }
    }
}

type Done = Rc<RefCell<Option<Box<dyn FnOnce(Option<Vec<FormValue>>)>>>>;

/// One field as it is built: its live state.
enum Live {
    Text(TextInput),
    Secret(TextInput),
    Choice(Prop<usize>),
}

impl Live {
    /// Reads the field (a password is taken out of its input, which wipes it).
    fn read(&self) -> FormValue {
        match self {
            Live::Text(input) => FormValue::Text(input.text.get_untracked()),
            Live::Secret(input) => FormValue::Secret(Secret::new(input.take_text().into_string())),
            Live::Choice(index) => FormValue::Choice(index.get_untracked()),
        }
    }
}

/// A chip of a choice: `secondaryContainer` while selected, with its label.
fn chip(
    page: &Rc<PageContext>,
    parts: &Parts,
    label: &str,
    selected: Memo<bool>,
    on_click: Rc<dyn Fn()>,
) -> Item {
    let root = Rectangle::new();
    parts.bind_px(&root.implicit_height, 36.0);
    parts.bind_pill(&root);
    {
        let (selected, on, off) = (
            selected.clone(),
            page.theme.color(roles::SECONDARY_CONTAINER),
            page.theme.color(roles::SURFACE_CONTAINER_HIGHEST),
        );
        root.color
            .bind(move || if selected.get() { on.get() } else { off.get() });
    }
    let text = parts.text(style::BODY_MEDIUM, roles::ON_SURFACE, label);
    root.add_child(&text);
    {
        let (selected, on, off) = (
            selected.clone(),
            page.theme.color(roles::ON_SECONDARY_CONTAINER),
            page.theme.color(roles::ON_SURFACE),
        );
        text.color
            .bind(move || if selected.get() { on.get() } else { off.get() });
    }
    let pad = parts.px(style::SPACING_L);
    {
        let pad = pad.clone();
        text.x.bind(move || pad.get());
    }
    {
        let (height, own) = (root.height.clone(), text.height.clone());
        text.y
            .bind(move || ((height.get() - own.get()) / 2.0).round());
    }
    {
        let (natural, pad) = (text.implicit_width.clone(), pad.clone());
        root.implicit_width
            .bind(move || natural.get() + 2.0 * pad.get());
    }
    let interaction = clickable(&root, None);
    parts.state_layer(&root, roles::ON_SURFACE, &interaction);
    interaction.clicked.connect(move |()| on_click()).detach();
    let accessible = root.accessible();
    accessible.role.set(Role::RadioButton);
    accessible.name.set(label.to_owned());
    accessible
        .states
        .bind(move || checked_states(selected.get()));
    root.item.clone()
}

/// Shows `spec` on the window's overlay; `on_done` gets the answers in field order (`None` on Cancel or when the
/// dialog is closed otherwise). Return in a text field accepts.
pub fn show_form(
    page: &Rc<PageContext>,
    overlay: &Rc<Overlay>,
    spec: FormSpec,
    on_done: Box<dyn FnOnce(Option<Vec<FormValue>>)>,
) {
    let parts = Parts::new(page.theme.clone(), page.style.clone());
    let content = Column::new();
    {
        let gap = parts.px(style::SPACING_M);
        content.spacing.bind(move || gap.get());
    }
    let mut lives: Vec<Live> = Vec::new();
    let mut choices: Vec<Prop<usize>> = Vec::new();
    // The choice fields first (a field's condition names one by index).
    for field in &spec.fields {
        choices.push(match &field.kind {
            FieldKind::Choice { initial, options } => {
                Prop::new((*initial).min(options.len().saturating_sub(1)))
            }
            _ => Prop::new(0),
        });
    }
    let mut first_input: Option<TextInput> = None;
    let mut inputs: Vec<TextInput> = Vec::new();
    for (index, field) in spec.fields.iter().enumerate() {
        let block = Column::new();
        content.add_child(&block);
        {
            let gap = parts.px(style::SPACING_XS);
            block.spacing.bind(move || gap.get());
        }
        {
            let width = content.width.clone();
            block.width.bind(move || width.get());
        }
        if let Some((choice, indices)) = field.shown_for.clone() {
            let selected = choices.get(choice).cloned();
            block.visible.bind(move || {
                selected
                    .as_ref()
                    .is_some_and(|selected| indices.contains(&selected.get()))
            });
        }
        let label = parts.text(style::BODY_SMALL, roles::ON_SURFACE_VARIANT, &field.label);
        block.add_child(&label);
        {
            let width = block.width.clone();
            label.width.bind(move || width.get());
        }
        match &field.kind {
            FieldKind::Text {
                initial,
                placeholder,
            } => {
                let built = parts.field(false, None);
                built.input.accessible().name.set(field.label.clone());
                built.input.text.set(initial.clone());
                built.input.placeholder_text.set(placeholder.clone());
                block.add_child(&built.item);
                {
                    let width = block.width.clone();
                    built.item.width.bind(move || width.get());
                }
                first_input.get_or_insert_with(|| built.input.clone());
                inputs.push(built.input.clone());
                lives.push(Live::Text(built.input.clone()));
            }
            FieldKind::Secret { placeholder } => {
                let built = parts.field(false, None);
                built.input.accessible().name.set(field.label.clone());
                built.input.echo_mode.set(EchoMode::Password);
                built
                    .input
                    .input_method_hints
                    .set(hypertk::text_input::InputMethodHints::SENSITIVE_DATA);
                built.input.placeholder_text.set(placeholder.clone());
                block.add_child(&built.item);
                {
                    let width = block.width.clone();
                    built.item.width.bind(move || width.get());
                }
                first_input.get_or_insert_with(|| built.input.clone());
                inputs.push(built.input.clone());
                lives.push(Live::Secret(built.input.clone()));
            }
            FieldKind::Choice { options, .. } => {
                let flow = Flow::new();
                block.add_child(&flow);
                {
                    let width = block.width.clone();
                    flow.width.bind(move || width.get());
                }
                {
                    let gap = parts.px(style::SPACING_S);
                    flow.spacing.bind(move || gap.get());
                }
                let selected = choices[index].clone();
                for (option, text) in options.iter().enumerate() {
                    let on = {
                        let selected = selected.clone();
                        Memo::new(move || selected.get() == option)
                    };
                    let pick = {
                        let selected = selected.clone();
                        Rc::new(move || selected.set(option))
                    };
                    let item = chip(page, &parts, text, on, pick);
                    flow.add_child(&item);
                }
                lives.push(Live::Choice(selected));
            }
        }
    }
    let lives = Rc::new(lives);
    let hidden: Vec<Option<(usize, Vec<usize>)>> = spec
        .fields
        .iter()
        .map(|field| field.shown_for.clone())
        .collect();
    let hidden = Rc::new(hidden);
    let choices = Rc::new(choices);
    // The answers, read once: before the dialog closes (Return) or as the content is destroyed (a button closes the
    // dialog first, then runs its action).
    let snapshot: Rc<RefCell<Option<Vec<FormValue>>>> = Rc::new(RefCell::new(None));
    let read = {
        let (lives, hidden, choices) = (lives.clone(), hidden.clone(), choices.clone());
        Rc::new(move || -> Vec<FormValue> {
            lives
                .iter()
                .zip(hidden.iter())
                .map(|(live, condition)| {
                    let value = live.read();
                    let shown = condition.as_ref().is_none_or(|(choice, indices)| {
                        choices
                            .get(*choice)
                            .is_some_and(|selected| indices.contains(&selected.get_untracked()))
                    });
                    match (shown, value) {
                        (false, FormValue::Secret(_)) => FormValue::Secret(Secret::empty()),
                        (false, FormValue::Text(_)) => FormValue::Text(String::new()),
                        (_, value) => value,
                    }
                })
                .collect()
        })
    };
    let done: Done = Rc::new(RefCell::new(Some(on_done)));
    let accept = {
        let (done, snapshot, read) = (done.clone(), snapshot.clone(), read.clone());
        Rc::new(move || {
            let values = snapshot.borrow_mut().take().unwrap_or_else(|| read());
            if let Some(done) = done.borrow_mut().take() {
                done(Some(values));
            }
        })
    };
    let cancel = {
        let (done, snapshot, read) = (done.clone(), snapshot.clone(), read.clone());
        Rc::new(move || {
            // A password is wiped, not kept.
            drop(snapshot.borrow_mut().take().unwrap_or_else(|| read()));
            if let Some(done) = done.borrow_mut().take() {
                done(None);
            }
        })
    };
    // As the dialog's content goes the answers are read (a button closes the dialog first and runs its action after),
    // and on the next turn of the loop a dialog nobody answered (Escape, a tap outside) answers `None`: the buttons'
    // handlers outlive the dialog, so the waiting side would otherwise wait for ever.
    {
        let (done, snapshot, read) = (done.clone(), snapshot.clone(), read.clone());
        content.scope().on_drop(move || {
            if snapshot.borrow().is_none() {
                *snapshot.borrow_mut() = Some(read());
            }
            let (done, snapshot) = (done.clone(), snapshot.clone());
            if let Some(event_loop) = EventLoop::current() {
                event_loop
                    .spawn_local(async move {
                        // A password is wiped, not kept.
                        drop(snapshot.borrow_mut().take());
                        if let Some(done) = done.borrow_mut().take() {
                            done(None);
                        }
                    })
                    .detach();
            }
        });
    }
    for input in &inputs {
        let (accept, overlay) = (accept.clone(), Rc::downgrade(overlay));
        input
            .accepted
            .connect(move |()| {
                accept();
                if let Some(overlay) = overlay.upgrade() {
                    overlay.dismiss();
                }
            })
            .detach();
    }
    overlay.show_dialog(DialogSpec {
        title: spec.title,
        text: spec.text,
        content: Some(content.item.clone()),
        buttons: vec![
            DialogButton::text("Cancel", {
                let cancel = cancel.clone();
                Rc::new(move || cancel())
            }),
            DialogButton {
                label: spec.accept,
                style: ButtonStyle::Text,
                on_click: accept,
            },
        ],
    });
    if let Some(first) = first_input {
        first.force_active_focus();
    }
}

#[cfg(test)]
mod tests;
