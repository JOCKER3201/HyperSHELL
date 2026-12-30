// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/KeybindsTab.qml and KeybindRow.qml (the list of shortcuts with its filter field)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: read-only. DMS edits its own keybind files; here the list is the compositor's own `j/binds` reply (HyperWM's
// IPC, parsed), grouped by what the shortcut's dispatcher does, with a filter; the shortcuts are edited in the
// compositor's Lua files (docs/SETTINGS.md section 5.6).
//
// Owner: settings-devices.

use std::rc::Rc;

use hypertk::{Item, Memo, Prop};
use serde::Deserialize;

use crate::controls::{ButtonStyle, Control, Placement, TextRole};
use crate::page::{PageContext, PageSpec, RowSpec, SectionSpec};

use super::ui;

/// The page's id.
pub const PAGE_ID: &str = "input/shortcuts";

/// What a shortcut does, for the grouping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// Launches a program.
    Applications,
    /// Acts on windows.
    Windows,
    /// Switches or moves to workspaces.
    Workspaces,
    /// Session and compositor: exit, reload, power, lock, submaps.
    System,
    /// Everything else.
    Other,
}

impl Group {
    /// Every group in display order.
    pub const ALL: [Group; 5] = [
        Group::Applications,
        Group::Windows,
        Group::Workspaces,
        Group::System,
        Group::Other,
    ];

    /// The section's title.
    pub fn title(self) -> &'static str {
        match self {
            Group::Applications => "Applications",
            Group::Windows => "Windows",
            Group::Workspaces => "Workspaces",
            Group::System => "System",
            Group::Other => "Other",
        }
    }
}

/// One reply entry of HyperWM's `j/binds` (the fields this page reads).
#[derive(Clone, Debug, Default, Deserialize)]
struct RawBind {
    #[serde(default)]
    mouse: bool,
    #[serde(default)]
    release: bool,
    #[serde(default)]
    locked: bool,
    #[serde(default)]
    modmask: u32,
    #[serde(default)]
    submap: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    keycode: u32,
    #[serde(default)]
    catch_all: bool,
    #[serde(default)]
    description: String,
    #[serde(default)]
    dispatcher: String,
    #[serde(default)]
    arg: String,
}

/// One shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bind {
    /// The keys, as the user presses them: `Super+Shift+Q`.
    pub keys: String,
    /// What it does: the description when it has one, else the dispatcher and its argument.
    pub action: String,
    /// The group.
    pub group: Group,
    /// The submap it is active in (empty: always).
    pub submap: String,
    /// Whether it also works while the screen is locked.
    pub locked: bool,
}

/// The modifier names of HyperWM's `modmask` (xkb's modifier bits), in the order they are written.
const MODIFIERS: [(u32, &str); 5] = [
    (64, "Super"),
    (4, "Ctrl"),
    (8, "Alt"),
    (1, "Shift"),
    (128, "AltGr"),
];

/// The modifiers of a mask as text: `Super+Shift` (empty for none; Caps and Num Lock are not shown).
pub fn modifier_names(mask: u32) -> Vec<&'static str> {
    MODIFIERS
        .iter()
        .filter(|(bit, _)| mask & bit != 0)
        .map(|(_, name)| *name)
        .collect()
}

/// The group of a dispatcher.
pub fn group_of(dispatcher: &str) -> Group {
    let name = dispatcher.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if has(&["exec"]) {
        Group::Applications
    } else if has(&["workspace"]) {
        Group::Workspaces
    } else if has(&[
        "window",
        "drag",
        "focus",
        "move",
        "resize",
        "float",
        "fullscreen",
        "pin",
        "close",
        "kill",
        "group",
        "swap",
        "cycle",
        "tile",
        "split",
        "center",
        "pseudo",
        "tag",
        "layout",
    ]) {
        Group::Windows
    } else if has(&[
        "exit",
        "dpms",
        "lock",
        "reload",
        "submap",
        "quit",
        "reboot",
        "power",
        "suspend",
        "config",
        "forcerenderreload",
        "global",
        "event",
    ]) {
        Group::System
    } else {
        Group::Other
    }
}

/// A mouse bind's key as text: `mouse:272` is the left button, `mouse_down` the wheel.
fn mouse_name(key: &str) -> String {
    match key {
        "mouse:272" => "Left click".to_owned(),
        "mouse:273" => "Right click".to_owned(),
        "mouse:274" => "Middle click".to_owned(),
        "mouse_down" => "Scroll down".to_owned(),
        "mouse_up" => "Scroll up".to_owned(),
        "mouse_left" => "Scroll left".to_owned(),
        "mouse_right" => "Scroll right".to_owned(),
        other => match other.strip_prefix("mouse:") {
            Some(code) => format!("Mouse button {code}"),
            None => other.to_owned(),
        },
    }
}

/// The key of a bind as text: its name, `code:N` for a key code, `any key` for a catch-all.
fn key_name(bind: &RawBind) -> String {
    if bind.catch_all {
        "any key".to_owned()
    } else if bind.mouse || bind.key.starts_with("mouse") {
        mouse_name(&bind.key)
    } else if !bind.key.is_empty() {
        // Letters are shown in capitals as keyboards print them.
        if bind.key.chars().count() == 1 {
            bind.key.to_uppercase()
        } else {
            bind.key.clone()
        }
    } else if bind.keycode != 0 {
        format!("code:{}", bind.keycode)
    } else {
        String::new()
    }
}

/// The shortcuts of a `j/binds` reply, in the compositor's order; an error text when the reply is no list.
pub fn parse_binds(reply: &str) -> Result<Vec<Bind>, String> {
    let raw: Vec<RawBind> = serde_json::from_str(reply).map_err(|error| error.to_string())?;
    Ok(raw
        .into_iter()
        .map(|bind| {
            let mut parts: Vec<String> = modifier_names(bind.modmask)
                .into_iter()
                .map(str::to_owned)
                .collect();
            let key = key_name(&bind);
            if !key.is_empty() {
                parts.push(key);
            }
            let keys = parts.join("+");
            let action = if !bind.description.is_empty() {
                bind.description.clone()
            } else {
                format!("{} {}", bind.dispatcher, bind.arg)
                    .trim()
                    .to_owned()
            };
            let release = if bind.release { " (on release)" } else { "" };
            Bind {
                keys: format!("{keys}{release}"),
                action,
                group: group_of(&bind.dispatcher),
                submap: bind.submap,
                locked: bind.locked,
            }
        })
        .collect())
}

/// The shortcuts that match a filter: every word of the filter is in the keys, the action or the group's title
/// (case-insensitive); an empty filter matches all.
pub fn filter<'a>(binds: &'a [Bind], text: &str) -> Vec<&'a Bind> {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    binds
        .iter()
        .filter(|bind| {
            let haystack = format!(
                "{} {} {}",
                bind.keys.to_lowercase(),
                bind.action.to_lowercase(),
                bind.group.title().to_lowercase()
            );
            words.iter().all(|word| haystack.contains(word.as_str()))
        })
        .collect()
}

/// The matches of a filter by group, in the display order; empty groups left out.
pub fn grouped<'a>(binds: &[&'a Bind]) -> Vec<(Group, Vec<&'a Bind>)> {
    Group::ALL
        .iter()
        .filter_map(|group| {
            let members: Vec<&Bind> = binds
                .iter()
                .copied()
                .filter(|bind| bind.group == *group)
                .collect();
            (!members.is_empty()).then_some((*group, members))
        })
        .collect()
}

/// The note on top of the page.
pub fn note_text(has_compositor_schema: bool) -> &'static str {
    if has_compositor_schema {
        "Shortcuts come from the compositor's configuration. They are edited in its Lua files."
    } else {
        "Shortcuts come from the compositor's configuration. They are edited in its Lua files, which this application cannot read here: HyperWM's settings schema (org.hyperde.hyperwm) is not installed."
    }
}

/// The page.
pub fn page() -> PageSpec {
    PageSpec::new(
        PAGE_ID,
        "input",
        "Keyboard shortcuts",
        "keyboard_command_key",
    )
    .hint("The compositor's shortcuts")
    .keywords(&[
        "shortcuts",
        "keybindings",
        "hotkeys",
        "key bindings",
        "binds",
        "super",
    ])
    .section(SectionSpec::untitled(vec![
        RowSpec::custom("input/shortcuts/list", "Shortcuts", &[], build_list)
            .icon("keyboard_command_key"),
    ]))
}

/// The state the list shows.
#[derive(Clone, Debug, PartialEq)]
enum Loaded {
    /// The request is out.
    Loading,
    /// The compositor's shortcuts.
    Binds(Vec<Bind>),
    /// No answer: why.
    Failed(String),
}

/// The control of the list row.
struct ShortcutList {
    item: Item,
    text: Memo<String>,
    parts: Vec<(&'static str, Item)>,
}

impl Control for ShortcutList {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        self.parts.clone()
    }
}

/// Builds the list: the note, the filter field and the groups.
fn build_list(context: &Rc<PageContext>, _row: &RowSpec) -> Rc<dyn Control> {
    let loaded: Prop<Loaded> = Prop::new(Loaded::Loading);
    let root = ui::stack(context, style_gap());
    let has_schema = context
        .store
        .model()
        .has_root(crate::data::schema::COMPOSITOR_SCHEMA);
    let note = ui::note_row(
        context,
        "info",
        ui::constant(note_text(has_schema).to_owned()),
    );
    root.add_child(&note);
    ui::fill_width(&root, &note);
    let field = ui::search_field(context, "Filter shortcuts", "Filter shortcuts");
    root.add_child(&field.item);
    ui::fill_width(&root, &field.item);
    let body = ui::stack(context, style_gap());
    root.add_child(&body);
    ui::fill_width(&root, &body);
    // The reply of `j/binds`, asked for again after every reload of the compositor's configuration (the shortcuts
    // are what the configuration says).
    {
        let load: Rc<dyn Fn()> = {
            let (context, loaded) = (context.clone(), loaded.clone());
            Rc::new(move || {
                let loaded = loaded.clone();
                request_binds(&context, move |reply| match reply {
                    Ok(text) => match parse_binds(&text) {
                        Ok(binds) => loaded.set(Loaded::Binds(binds)),
                        Err(error) => {
                            loaded.set(Loaded::Failed(format!("unreadable reply: {error}")))
                        }
                    },
                    Err(error) => loaded.set(Loaded::Failed(error)),
                });
            })
        };
        load();
        if let Some(hyperwm) = context.services.hyperwm() {
            let subscription = hyperwm.subscribe(move |change| {
                if matches!(change, hypertk_svc_hyperwm::Change::ConfigReloaded) {
                    load();
                }
            });
            root.scope().on_drop(move || drop(subscription));
        }
    }
    // The visible groups follow the reply and the filter.
    let summary = {
        let (loaded, text) = (loaded.clone(), field.text());
        Memo::new(move || match loaded.get() {
            Loaded::Loading => "Loading shortcuts".to_owned(),
            Loaded::Failed(error) => format!("No shortcuts: {error}"),
            Loaded::Binds(binds) => {
                let shown = filter(&binds, &text.get()).len();
                format!("{shown} of {} shortcuts", binds.len())
            }
        })
    };
    {
        let (context, body, loaded, text, kit_summary) = (
            context.clone(),
            body.clone(),
            loaded.clone(),
            field.text(),
            summary.clone(),
        );
        let kit = crate::controls::Kit::new(&context);
        let shown: std::cell::RefCell<Vec<Item>> = std::cell::RefCell::new(Vec::new());
        root.scope().effect(move || {
            let state = loaded.get();
            let query = text.get();
            hypertk::untracked(|| {
                for old in shown.borrow_mut().drain(..) {
                    old.destroy();
                }
                let mut built: Vec<Item> = Vec::new();
                match &state {
                    Loaded::Binds(binds) => {
                        let matches = filter(binds, &query);
                        if matches.is_empty() {
                            built.push(kit.empty_state(
                                "keyboard_command_key",
                                ui::constant("No matching shortcuts".to_owned()),
                            ));
                        }
                        for (group, members) in grouped(&matches) {
                            let title = kit.text(
                                ui::constant(group.title().to_owned()),
                                TextRole::Label,
                                false,
                            );
                            built.push(title);
                            let rows: Vec<Item> = members
                                .iter()
                                .map(|bind| shortcut_row(&kit, bind))
                                .collect();
                            built.push(kit.group(ui::constant(rows)));
                        }
                    }
                    Loaded::Loading => built.push(kit.spinner()),
                    Loaded::Failed(_) => {
                        built.push(kit.empty_state("keyboard_command_key", kit_summary.clone()))
                    }
                }
                for item in built {
                    body.add_child(&item);
                    ui::fill_width(&body, &item);
                    shown.borrow_mut().push(item);
                }
            });
        });
    }
    root.accessible().name.set("Keyboard shortcuts".to_owned());
    let parts = vec![("note", note), ("filter", field.item.clone())];
    Rc::new(ShortcutList {
        item: root.item.clone(),
        text: summary,
        parts,
    })
}

/// Asks the compositor for its binds (`j/binds`) on the hub's own connection: the helper's `request` reports every
/// reply that is not `ok` as an error, which a query's JSON is not.
fn request_binds(context: &Rc<PageContext>, done: impl FnOnce(Result<String, String>) + 'static) {
    match context.services.hyperwm() {
        Some(hyperwm) => {
            let ipc = hyperwm.ipc();
            context.services.spawn(async move {
                done(
                    ipc.request("j/binds")
                        .await
                        .map_err(|error| error.to_string()),
                );
            });
        }
        None => done(Err("no compositor is running".to_owned())),
    }
}

/// DMS's gap between a list's elements (`spacingS`).
fn style_gap() -> f32 {
    crate::style::SPACING_S
}

/// One shortcut as a list row: the action with its keys at the end (and its submap as the hint).
fn shortcut_row(kit: &crate::controls::Kit, bind: &Bind) -> Item {
    let hint = match (bind.submap.is_empty(), bind.locked) {
        (true, false) => String::new(),
        (false, false) => format!("In the submap {}", bind.submap),
        (true, true) => "Also while the screen is locked".to_owned(),
        (false, true) => format!("In the submap {}, also while locked", bind.submap),
    };
    let keys = kit.button(
        ui::constant(bind.keys.clone()),
        None,
        ButtonStyle::Tonal,
        ui::constant(false),
        Rc::new(|| {}),
    );
    kit.list_row(crate::controls::ListRowSpec {
        icon: Some(ui::constant("keyboard".to_owned())),
        title: ui::constant(bind.action.clone()),
        hint: ui::constant(hint),
        trailing: vec![keys],
        on_click: None,
        selected: ui::constant(false),
        enabled: ui::constant(true),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reply in the format of HyperWM's `j/binds` (`binds_request` in crates/compositor/src/ipc/s1/commands.rs).
    const REPLY: &str = r#"[
{"locked": false, "mouse": false, "release": false, "repeat": false, "longPress": false, "non_consuming": false,
 "auto_consuming": false, "has_description": true, "modmask": 64, "submap": "", "submap_universal": false,
 "key": "q", "keycode": 0, "catch_all": false, "description": "Close the window", "allow_input_capture": false,
 "dispatcher": "killactive", "arg": ""},
{"locked": false, "mouse": false, "release": false, "repeat": false, "longPress": false, "non_consuming": false,
 "auto_consuming": false, "has_description": false, "modmask": 65, "submap": "", "submap_universal": false,
 "key": "Return", "keycode": 0, "catch_all": false, "description": "", "allow_input_capture": false,
 "dispatcher": "exec", "arg": "terminal"},
{"locked": true, "mouse": false, "release": false, "repeat": true, "longPress": false, "non_consuming": false,
 "auto_consuming": false, "has_description": false, "modmask": 0, "submap": "", "submap_universal": false,
 "key": "", "keycode": 123, "catch_all": false, "description": "", "allow_input_capture": false,
 "dispatcher": "exec", "arg": "volume up"},
{"locked": false, "mouse": true, "release": false, "repeat": false, "longPress": false, "non_consuming": false,
 "auto_consuming": false, "has_description": false, "modmask": 64, "submap": "resize", "submap_universal": false,
 "key": "mouse:272", "keycode": 0, "catch_all": false, "description": "", "allow_input_capture": false,
 "dispatcher": "movewindow", "arg": ""},
{"locked": false, "mouse": false, "release": false, "repeat": false, "longPress": false, "non_consuming": false,
 "auto_consuming": false, "has_description": false, "modmask": 72, "submap": "", "submap_universal": false,
 "key": "3", "keycode": 0, "catch_all": false, "description": "", "allow_input_capture": false,
 "dispatcher": "movetoworkspace", "arg": "3"}
]"#;

    #[test]
    fn the_reply_of_j_binds_becomes_a_list_of_shortcuts() {
        let binds = parse_binds(REPLY).unwrap();
        assert_eq!(binds.len(), 5);
        assert_eq!(binds[0].keys, "Super+Q");
        assert_eq!(binds[0].action, "Close the window");
        assert_eq!(binds[0].group, Group::Windows);
        // 65 = Super (64) + Shift (1); no description: the dispatcher and its argument.
        assert_eq!(binds[1].keys, "Super+Shift+Return");
        assert_eq!(binds[1].action, "exec terminal");
        assert_eq!(binds[1].group, Group::Applications);
        // A key code instead of a name; locked.
        assert_eq!(binds[2].keys, "code:123");
        assert!(binds[2].locked);
        // A mouse bind in a submap.
        assert_eq!(binds[3].keys, "Super+Left click");
        assert_eq!(binds[3].submap, "resize");
        // 72 = Super (64) + Alt (8).
        assert_eq!(binds[4].keys, "Super+Alt+3");
        assert_eq!(binds[4].group, Group::Workspaces);
    }

    #[test]
    fn a_reply_that_is_no_list_is_an_error() {
        assert!(parse_binds("not json").is_err());
        assert!(parse_binds("{}").is_err());
        assert_eq!(parse_binds("[]").unwrap(), Vec::new());
    }

    #[test]
    fn modifier_bits_are_xkbs_and_caps_and_num_lock_are_not_shown() {
        // Shift 1, Caps 2, Ctrl 4, Alt 8, Mod2 (Num) 16, Mod3 32, Super 64, Mod5 (AltGr) 128.
        assert_eq!(modifier_names(0), Vec::<&str>::new());
        assert_eq!(
            modifier_names(64 | 4 | 8 | 1),
            ["Super", "Ctrl", "Alt", "Shift"]
        );
        assert_eq!(modifier_names(2 | 16), Vec::<&str>::new());
        assert_eq!(modifier_names(128), ["AltGr"]);
    }

    #[test]
    fn dispatchers_fall_into_groups() {
        assert_eq!(group_of("exec"), Group::Applications);
        assert_eq!(group_of("execr"), Group::Applications);
        assert_eq!(group_of("workspace"), Group::Workspaces);
        assert_eq!(group_of("movetoworkspacesilent"), Group::Workspaces);
        assert_eq!(group_of("togglefloating"), Group::Windows);
        assert_eq!(group_of("movefocus"), Group::Windows);
        // The mouse drag of a window (`movewindow`/`resizewindow` on a mouse bind) is about windows, not "Other".
        assert_eq!(group_of("movewindow"), Group::Windows);
        assert_eq!(group_of("resizewindow"), Group::Windows);
        assert_eq!(group_of("exit"), Group::System);
        assert_eq!(group_of("dpms"), Group::System);
        assert_eq!(group_of("something-new"), Group::Other);
    }

    #[test]
    fn the_filter_needs_every_word_in_the_keys_the_action_or_the_group() {
        let binds = parse_binds(REPLY).unwrap();
        assert_eq!(filter(&binds, "").len(), 5);
        assert_eq!(filter(&binds, "super q").len(), 1);
        assert_eq!(filter(&binds, "TERMINAL").len(), 1);
        assert_eq!(filter(&binds, "workspaces").len(), 1);
        assert_eq!(filter(&binds, "resize super").len(), 0);
        let matches = filter(&binds, "super");
        let groups = grouped(&matches);
        let order: Vec<Group> = groups.iter().map(|(group, _)| *group).collect();
        assert_eq!(
            order,
            [Group::Applications, Group::Windows, Group::Workspaces]
        );
    }

    #[test]
    fn the_note_names_the_missing_schema_only_without_it() {
        assert!(!note_text(true).contains("not installed"));
        assert!(note_text(false).contains("org.hyperde.hyperwm"));
        assert!(note_text(false).starts_with(note_text(true).trim_end_matches('.')));
    }

    #[test]
    fn the_page_has_one_list_row() {
        let page = page();
        assert_eq!(page.id, "input/shortcuts");
        assert_eq!(page.category, "input");
        assert_eq!(page.rows().count(), 1);
        assert!(page.placed_keys().is_empty());
    }
}
