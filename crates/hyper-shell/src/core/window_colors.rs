// hyper-shell, no QML counterpart: the colours of HyperWM that follow the shell's colour theme. DankMaterialShell
// generated them from its theme (its `hypr-colors` template); inside HyperWM the shell sets them itself, with the same
// mapping of Material roles to options.
//
// HyperWM's embed contract has no call that sets an option, so the shell sends `hyperctl keyword` requests to the
// compositor's own request socket in process (`host_calls::keyword`). Such a value lives in HyperWM's run-time layer:
// it is never written to a file, and it survives a configuration reload unless the files changed its key. A colour the
// user's own files set stays the user's: after the start and after every reload the shell reads `j/configsources`,
// which lists the options the files set (their winning write and the writes it overrides, each with its layer) apart
// from the run-time layer, and manages only the options no file sets. The shell's own run-time values are therefore
// never taken for the user's. It writes only what differs from what it set (remembered per option and, after a reload,
// checked against the run-time layer): a reload, which setting a value can itself cause, never leads to another write
// of the same values, so nothing loops. An option HyperWM does not know is skipped quietly. Headless (no compositor)
// nothing happens.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::{Rc, Weak};

use hypertk::core::geom::Color;
use hypertk::{Memo, Subscription};
use hypertk_svc_hyperwm::Event;

use crate::core::theme::Theme;
use crate::embedded::host_calls;
use crate::services::hyperwm::HyperwmState;

/// The Material role an option takes its colour from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Primary,
    Tertiary,
    Outline,
    Error,
}

/// One option of the mapping: its name as `hyperctl getoption` names it, the role and the alpha (0 to 255).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mapping {
    pub option: &'static str,
    pub role: Role,
    pub alpha: u8,
}

const fn map(option: &'static str, role: Role, alpha: u8) -> Mapping {
    Mapping {
        option,
        role,
        alpha,
    }
}

/// Every option the shell colours from its theme (DankMaterialShell's mapping, and the shadow, which it did not
/// theme).
pub const MAPPING: [Mapping; 17] = [
    map("general:col.active_border", Role::Primary, 0xff),
    map("general:col.inactive_border", Role::Outline, 0xff),
    map("group:col.border_active", Role::Primary, 0xff),
    map("group:col.border_inactive", Role::Outline, 0xff),
    map("group:col.border_locked_active", Role::Error, 0xff),
    map("group:col.border_locked_inactive", Role::Outline, 0xff),
    map("group:groupbar:col.active", Role::Primary, 0xff),
    map("group:groupbar:col.inactive", Role::Outline, 0xff),
    map("group:groupbar:col.locked_active", Role::Error, 0xff),
    map("group:groupbar:col.locked_inactive", Role::Outline, 0xff),
    map("decoration:glow:color", Role::Primary, 0xee),
    map("decoration:glow:color_inactive", Role::Outline, 0xee),
    map("decoration:blur:acrylic:tint", Role::Primary, 0x14),
    map("decoration:blur:aurora:color1", Role::Primary, 0x29),
    map("decoration:blur:aurora:color2", Role::Tertiary, 0x7a),
    map("decoration:blur:fluid_jar:color", Role::Primary, 0xcc),
    map("decoration:shadow:color", Role::Primary, 0xaa),
];

/// The theme's colours the mapping uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub primary: Color,
    pub tertiary: Color,
    pub outline: Color,
    pub error: Color,
}

impl Palette {
    fn role(&self, role: Role) -> Color {
        match role {
            Role::Primary => self.primary,
            Role::Tertiary => self.tertiary,
            Role::Outline => self.outline,
            Role::Error => self.error,
        }
    }
}

/// A colour in HyperWM's classic text form `rgba(RRGGBBAA)` with the alpha given (the colour's own alpha is ignored).
pub fn rgba_text(color: Color, alpha: u8) -> String {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "rgba({:02x}{:02x}{:02x}{:02x})",
        channel(color.r),
        channel(color.g),
        channel(color.b),
        alpha
    )
}

/// The value the mapping gives the option `mapping` names for `palette`.
pub fn value_of(mapping: &Mapping, palette: &Palette) -> String {
    rgba_text(palette.role(mapping.role), mapping.alpha)
}

/// Where HyperWM's options come from (`j/configsources`), as the shell needs it, by dotted key (`general.col.active_border`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    /// The options a configuration file sets (any layer but the run-time one).
    pub files: BTreeSet<String>,
    /// The run-time values (the keys that have one) as text.
    pub runtime: BTreeMap<String, String>,
}

/// The dotted key of an option as `j/configsources` names it (`general:col.active_border` is `general.col.active_border`).
pub fn source_key(option: &str) -> String {
    option.replace(':', ".")
}

/// Reads a `j/configsources` reply: `None` when it is not a sources report.
pub fn parse_sources(reply: &str) -> Option<Sources> {
    let report: serde_json::Value = serde_json::from_str(reply).ok()?;
    let options = report.get("options")?.as_array()?;
    let from_files = |layer: Option<&str>| layer.is_some_and(|layer| layer != "runtime");
    let mut sources = Sources::default();
    for option in options {
        let key = option.get("key").and_then(serde_json::Value::as_str)?;
        let layer = |origin: &serde_json::Value| {
            origin
                .get("layer")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        let winning = option.get("origin").and_then(layer);
        let chain = option
            .get("chain")
            .and_then(serde_json::Value::as_array)
            .map(|chain| {
                chain
                    .iter()
                    .filter_map(|item| item.get("origin").and_then(layer))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if from_files(winning.as_deref()) || chain.iter().any(|l| from_files(Some(l))) {
            sources.files.insert(key.to_owned());
        }
    }
    for value in report
        .get("runtime")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(key) = value.get("key").and_then(serde_json::Value::as_str) {
            let text = match value.get("value") {
                Some(serde_json::Value::String(text)) => text.clone(),
                Some(other) => other.to_string(),
                None => String::new(),
            };
            sources.runtime.insert(key.to_owned(), text);
        }
    }
    Some(sources)
}

/// What the shell asks of HyperWM: whether it knows an option, where the options come from, and setting one at run
/// time. Nothing here writes except `set`.
pub trait ColorOptions {
    /// `Some(true)` when HyperWM reports the option as set (by a file or at run time), `Some(false)` when it is not,
    /// `None` when HyperWM knows no such option.
    fn is_set(&self, option: &str) -> Option<bool>;
    /// `j/configsources` of the committed generation, `None` when it cannot be had.
    fn sources(&self) -> Option<Sources>;
    /// Sets the option at run time; whether HyperWM took the value.
    fn set(&self, option: &str, value: &str) -> bool;
}

/// HyperWM's request socket in process.
struct Socket;

impl ColorOptions for Socket {
    fn is_set(&self, option: &str) -> Option<bool> {
        host_calls::option_is_set(option)
    }

    fn sources(&self) -> Option<Sources> {
        parse_sources(&host_calls::config_sources()?)
    }

    fn set(&self, option: &str, value: &str) -> bool {
        match host_calls::keyword(option, value) {
            Ok(()) => true,
            Err(reply) => {
                log::debug!("window colours: HyperWM did not take {option} {value}: {reply}");
                false
            }
        }
    }
}

/// The state both the theme's and the reload's handlers work on.
struct Applier {
    options: Box<dyn ColorOptions>,
    palette: RefCell<Palette>,
    /// The indices into [`MAPPING`] the shell manages: those HyperWM knows and no file sets. Chosen at the start and
    /// after every reload.
    managed: RefCell<Vec<usize>>,
    /// What the shell last set, per option.
    ours: RefCell<BTreeMap<&'static str, String>>,
    /// How often the options were chosen (tests).
    #[cfg(test)]
    reselects: std::cell::Cell<usize>,
}

impl Applier {
    /// Chooses the options to manage, then sets what differs. Only the start and a reload may call it, and it writes
    /// nothing that is already there, so the reload a write may cause ends it.
    fn reselect(&self) {
        #[cfg(test)]
        self.reselects.set(self.reselects.get() + 1);
        let sources = self.options.sources();
        let managed: Vec<usize> = MAPPING
            .iter()
            .enumerate()
            .filter(|(_, mapping)| match self.options.is_set(mapping.option) {
                None => false,
                Some(set) => match &sources {
                    // Set by a file is the user's; a run-time value alone (the shell's own) is not.
                    Some(sources) => !sources.files.contains(&source_key(mapping.option)),
                    // No report: a set option is the user's unless it is one the shell set.
                    None => !set || self.ours.borrow().contains_key(mapping.option),
                },
            })
            .map(|(index, _)| index)
            .collect();
        log::info!(
            "window colours: following the theme with {} of {} options",
            managed.len(),
            MAPPING.len()
        );
        *self.managed.borrow_mut() = managed;
        self.apply(sources.as_ref());
    }

    /// Sets the managed options from the current palette, those whose value differs from what the shell set, or that
    /// the run-time layer (when known) no longer holds.
    fn apply(&self, sources: Option<&Sources>) {
        let palette = *self.palette.borrow();
        for &index in self.managed.borrow().iter() {
            let mapping = &MAPPING[index];
            let value = value_of(mapping, &palette);
            let present = sources
                .is_none_or(|sources| sources.runtime.contains_key(&source_key(mapping.option)));
            if present && self.ours.borrow().get(mapping.option) == Some(&value) {
                continue;
            }
            if self.options.set(mapping.option, &value) {
                self.ours.borrow_mut().insert(mapping.option, value);
            }
        }
    }
}

/// HyperWM's colours following the theme while the shell lives; stops when dropped.
pub struct WindowColors {
    _applier: Rc<Applier>,
    _palette: Memo<Palette>,
    _theme: Subscription,
    _reload: Option<Subscription>,
}

impl WindowColors {
    /// Follows `theme` on HyperWM's request socket; inert headless.
    pub fn new(theme: &Theme, hyperwm: &Rc<HyperwmState>) -> Rc<WindowColors> {
        WindowColors::with_options(theme, hyperwm, Box::new(Socket))
    }

    fn with_options(
        theme: &Theme,
        hyperwm: &Rc<HyperwmState>,
        options: Box<dyn ColorOptions>,
    ) -> Rc<WindowColors> {
        let embedded = hyperwm.is_embedded();
        let palette = {
            let (primary, tertiary, outline, error) = (
                theme.primary.clone(),
                theme.tertiary.clone(),
                theme.outline.clone(),
                theme.error.clone(),
            );
            Memo::new(move || Palette {
                primary: primary.get(),
                tertiary: tertiary.get(),
                outline: outline.get(),
                error: error.get(),
            })
        };
        let applier = Rc::new(Applier {
            options,
            palette: RefCell::new(palette.get_untracked()),
            managed: RefCell::new(Vec::new()),
            ours: RefCell::new(BTreeMap::new()),
            #[cfg(test)]
            reselects: std::cell::Cell::new(0),
        });
        let theme_subscription = {
            let applier = Rc::downgrade(&applier);
            palette.on_change(move |palette| {
                if let Some(applier) = Weak::upgrade(&applier) {
                    *applier.palette.borrow_mut() = *palette;
                    applier.apply(None);
                }
            })
        };
        let reload = embedded.then(|| {
            let applier = Rc::downgrade(&applier);
            hyperwm.raw_event.connect(move |event| {
                if matches!(event, Event::ConfigReloaded)
                    && let Some(applier) = Weak::upgrade(&applier)
                {
                    applier.reselect();
                }
            })
        });
        if embedded {
            applier.reselect();
        }
        Rc::new(WindowColors {
            _applier: applier,
            _palette: palette,
            _theme: theme_subscription,
            _reload: reload,
        })
    }

    /// The options the shell manages now (names).
    #[cfg(test)]
    fn managed(&self) -> Vec<&'static str> {
        self._applier
            .managed
            .borrow()
            .iter()
            .map(|&index| MAPPING[index].option)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    use hypertk::embedded::contract::Event as EmbedEvent;

    use super::*;
    use crate::embedded::host_calls::testing;

    fn color(r: u8, g: u8, b: u8) -> Color {
        Color::from_rgba8(r, g, b, 255)
    }

    fn palette() -> Palette {
        Palette {
            primary: color(0x12, 0x34, 0x56),
            tertiary: color(0xab, 0xcd, 0xef),
            outline: color(0x80, 0x80, 0x80),
            error: color(0xff, 0x00, 0x10),
        }
    }

    fn text_of(option: &str) -> String {
        let mapping = MAPPING.iter().find(|m| m.option == option).unwrap();
        value_of(mapping, &palette())
    }

    #[test]
    fn colours_are_written_as_rgba_with_the_mappings_alpha() {
        assert_eq!(rgba_text(color(0, 0, 0), 0xff), "rgba(000000ff)");
        assert_eq!(
            rgba_text(Color::new(1.0, 0.5, 0.0, 0.3), 0x14),
            "rgba(ff800014)"
        );
        assert_eq!(text_of("general:col.active_border"), "rgba(123456ff)");
        assert_eq!(text_of("general:col.inactive_border"), "rgba(808080ff)");
        assert_eq!(text_of("group:col.border_locked_active"), "rgba(ff0010ff)");
        assert_eq!(
            text_of("group:groupbar:col.locked_inactive"),
            "rgba(808080ff)"
        );
        assert_eq!(text_of("decoration:glow:color"), "rgba(123456ee)");
        assert_eq!(text_of("decoration:glow:color_inactive"), "rgba(808080ee)");
        assert_eq!(text_of("decoration:blur:acrylic:tint"), "rgba(12345614)");
        assert_eq!(text_of("decoration:blur:aurora:color1"), "rgba(12345629)");
        assert_eq!(text_of("decoration:blur:aurora:color2"), "rgba(abcdef7a)");
        assert_eq!(text_of("decoration:blur:fluid_jar:color"), "rgba(123456cc)");
        assert_eq!(text_of("decoration:shadow:color"), "rgba(123456aa)");
    }

    #[test]
    fn the_table_names_each_option_once() {
        let mut names: Vec<&str> = MAPPING.iter().map(|m| m.option).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), MAPPING.len());
    }

    /// A HyperWM that reports options as set when the user's files set them or a run-time value exists.
    #[derive(Default)]
    struct FakeOptions {
        set_by_user: RefCell<Vec<&'static str>>,
        unknown: RefCell<Vec<&'static str>>,
        values: RefCell<BTreeMap<String, String>>,
        writes: Cell<usize>,
        /// A write changed a value: HyperWM posts `configreloaded`.
        reload_pending: Cell<bool>,
    }

    impl ColorOptions for Rc<FakeOptions> {
        fn is_set(&self, option: &str) -> Option<bool> {
            if self.unknown.borrow().contains(&option) {
                return None;
            }
            Some(
                self.set_by_user.borrow().contains(&option)
                    || self.values.borrow().contains_key(option),
            )
        }

        fn sources(&self) -> Option<Sources> {
            Some(Sources {
                files: self
                    .set_by_user
                    .borrow()
                    .iter()
                    .map(|option| source_key(option))
                    .collect(),
                runtime: self
                    .values
                    .borrow()
                    .iter()
                    .map(|(option, value)| (source_key(option), value.clone()))
                    .collect(),
            })
        }

        fn set(&self, option: &str, value: &str) -> bool {
            self.writes.set(self.writes.get() + 1);
            self.values
                .borrow_mut()
                .insert(option.to_owned(), value.to_owned());
            // Every keyword, changed or not, comes back as `ConfigReloaded` (HyperWM's `after_option_change`).
            self.reload_pending.set(true);
            true
        }
    }

    fn theme() -> Rc<Theme> {
        let settings = crate::core::settings::Settings::in_memory(true);
        let theme = Theme::new(&settings, None);
        theme.generate();
        theme
    }

    #[test]
    fn headless_nothing_happens() {
        let fake = Rc::new(FakeOptions::default());
        let colors =
            WindowColors::with_options(&theme(), &HyperwmState::headless(), Box::new(fake.clone()));
        assert_eq!(fake.writes.get(), 0);
        assert!(colors.managed().is_empty());
    }

    #[test]
    fn only_options_the_files_leave_unset_are_managed_and_a_reload_chooses_again() {
        let (_host, compositor) = testing::compositor(vec![testing::output(1, "DP-1", false)]);
        let hyperwm = HyperwmState::embedded(compositor.clone());
        let fake = Rc::new(FakeOptions::default());
        *fake.set_by_user.borrow_mut() = vec!["general:col.active_border"];
        *fake.unknown.borrow_mut() = vec!["decoration:blur:fluid_jar:color"];
        let colors = WindowColors::with_options(&theme(), &hyperwm, Box::new(fake.clone()));
        let managed = colors.managed();
        assert_eq!(managed.len(), MAPPING.len() - 2);
        assert!(!managed.contains(&"general:col.active_border"));
        assert!(!managed.contains(&"decoration:blur:fluid_jar:color"));
        assert_eq!(fake.writes.get(), managed.len());
        assert!(
            !fake
                .values
                .borrow()
                .contains_key("general:col.active_border")
        );
        // A reload drops the run-time values, and the user's file now sets another option.
        fake.values.borrow_mut().clear();
        *fake.set_by_user.borrow_mut() = vec!["decoration:shadow:color"];
        fake.writes.set(0);
        compositor.handle_event(&EmbedEvent::Bell(None));
        assert_eq!(fake.writes.get(), 0);
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        let managed = colors.managed();
        assert!(managed.contains(&"general:col.active_border"));
        assert!(!managed.contains(&"decoration:shadow:color"));
        assert_eq!(fake.writes.get(), managed.len());
    }

    /// A new primary colour for the theme.
    fn recolour(theme: &Theme, color: Color) {
        let mut table = (*theme.scheme.get()).clone();
        table.insert("primary".to_owned(), [color, color]);
        theme.scheme.set(Rc::new(table));
    }

    // HyperWM reports an option with a run-time value as set, and a reload keeps such values: the shell's own value
    // must not pass for the user's, so two theme changes in a row change the colour twice, across a reload too.
    #[test]
    fn the_colour_follows_every_theme_change_also_across_a_reload() {
        let (_host, compositor) = testing::compositor(vec![testing::output(1, "DP-1", false)]);
        let hyperwm = HyperwmState::embedded(compositor.clone());
        let fake = Rc::new(FakeOptions::default());
        let theme = theme();
        let colors = WindowColors::with_options(&theme, &hyperwm, Box::new(fake.clone()));
        let border = "general:col.active_border";
        let value = |fake: &Rc<FakeOptions>| fake.values.borrow().get(border).cloned();
        assert!(colors.managed().contains(&border));
        recolour(&theme, Color::from_rgba8(1, 2, 3, 255));
        assert_eq!(value(&fake).as_deref(), Some("rgba(010203ff)"));
        // The value is reported as set now, as HyperWM does.
        assert_eq!(fake.is_set(border), Some(true));
        recolour(&theme, Color::from_rgba8(4, 5, 6, 255));
        assert_eq!(value(&fake).as_deref(), Some("rgba(040506ff)"));
        // A reload that keeps the run-time values: the option is still the shell's.
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        assert!(colors.managed().contains(&border), "{:?}", colors.managed());
        recolour(&theme, Color::from_rgba8(7, 8, 9, 255));
        assert_eq!(value(&fake).as_deref(), Some("rgba(070809ff)"));
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        recolour(&theme, Color::from_rgba8(10, 11, 12, 255));
        assert_eq!(value(&fake).as_deref(), Some("rgba(0a0b0cff)"));
        // A user's file that sets the colour still wins, with the shell's value there too.
        *fake.set_by_user.borrow_mut() = vec!["general:col.active_border"];
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        assert!(!colors.managed().contains(&border));
        recolour(&theme, Color::from_rgba8(13, 14, 15, 255));
        assert_ne!(value(&fake).as_deref(), Some("rgba(0d0e0fff)"));
    }

    // A write that changes a value makes HyperWM reload, and the reload must not lead to more writes: after the start
    // and after a reload the reselects and the keyword calls stay bounded.
    #[test]
    fn a_reload_caused_by_the_shells_own_writes_ends_there() {
        let (_host, compositor) = testing::compositor(vec![testing::output(1, "DP-1", false)]);
        let hyperwm = HyperwmState::embedded(compositor.clone());
        let fake = Rc::new(FakeOptions::default());
        let theme = theme();
        let colors = WindowColors::with_options(&theme, &hyperwm, Box::new(fake.clone()));
        let applier = &colors._applier;
        // The start's writes post a reload; HyperWM's reloads follow until none is pending (at most 10 here).
        let mut reloads = 0;
        while fake.reload_pending.replace(false) && reloads < 10 {
            reloads += 1;
            compositor.handle_event(&EmbedEvent::ConfigReloaded);
        }
        assert_eq!(
            reloads, 1,
            "one reload for the start's writes, none after it"
        );
        assert_eq!(applier.reselects.get(), 2);
        assert_eq!(fake.writes.get(), MAPPING.len(), "each option written once");
        // A reload of HyperWM's own (the files changed): nothing is written again.
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        assert_eq!(fake.writes.get(), MAPPING.len());
        assert!(!fake.reload_pending.get());
        // A theme change writes only the colours that changed, and its reload ends there too.
        recolour(&theme, Color::from_rgba8(1, 2, 3, 255));
        let after_change = fake.writes.get();
        assert!(after_change > MAPPING.len());
        assert!(after_change <= 2 * MAPPING.len());
        while fake.reload_pending.replace(false) {
            compositor.handle_event(&EmbedEvent::ConfigReloaded);
        }
        assert_eq!(fake.writes.get(), after_change);
        // The same colour again writes nothing.
        recolour(&theme, Color::from_rgba8(1, 2, 3, 255));
        assert_eq!(fake.writes.get(), after_change);
        // A reload that dropped the run-time values (HyperWM's `reload`) puts them back, once.
        fake.values.borrow_mut().clear();
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        assert_eq!(fake.writes.get(), after_change + colors.managed().len());
        while fake.reload_pending.replace(false) {
            compositor.handle_event(&EmbedEvent::ConfigReloaded);
        }
        assert_eq!(fake.writes.get(), after_change + colors.managed().len());
    }

    #[test]
    fn a_sources_report_tells_the_files_from_the_runtime_layer() {
        let reply = r#"{"generation":3,"program":"hyper_wm","options":[
            {"key":"general.col.active_border","value":"x","effective":null,
             "origin":{"layer":"runtime","rank":9,"file":null,"line":null,"seq":1},
             "chain":[{"value":"y","origin":{"layer":"main","rank":3,"file":"/a","line":4,"seq":0}}]},
            {"key":"decoration.shadow.color","value":"x","effective":null,
             "origin":{"layer":"runtime","rank":9,"file":null,"line":null,"seq":2},"chain":[]},
            {"key":"general.gaps_in","value":1,"effective":null,
             "origin":{"layer":"module","rank":4,"file":"/b","line":1,"seq":3},"chain":[]}],
            "lists":[],"runtime":[{"key":"decoration.shadow.color","value":"rgba(1)","kind":"keyword"}]}"#;
        let sources = parse_sources(reply).expect("a report");
        assert!(sources.files.contains("general.col.active_border"));
        assert!(sources.files.contains("general.gaps_in"));
        assert!(!sources.files.contains("decoration.shadow.color"));
        assert_eq!(
            sources
                .runtime
                .get("decoration.shadow.color")
                .map(String::as_str),
            Some("rgba(1)")
        );
        assert_eq!(parse_sources("no such thing"), None);
        assert_eq!(
            source_key("group:groupbar:col.active"),
            "group.groupbar.col.active"
        );
    }

    // The shell's own values from an earlier run are found again after a restart, and are not the user's.
    #[test]
    fn run_time_values_of_an_earlier_shell_are_not_taken_for_the_users() {
        let (_host, compositor) = testing::compositor(vec![testing::output(1, "DP-1", false)]);
        let hyperwm = HyperwmState::embedded(compositor);
        let fake = Rc::new(FakeOptions::default());
        fake.values.borrow_mut().insert(
            "general:col.active_border".to_owned(),
            "rgba(000000ff)".to_owned(),
        );
        let colors = WindowColors::with_options(&theme(), &hyperwm, Box::new(fake.clone()));
        assert!(colors.managed().contains(&"general:col.active_border"));
    }

    #[test]
    fn a_theme_change_sets_only_the_managed_options() {
        let (_host, compositor) = testing::compositor(vec![testing::output(1, "DP-1", false)]);
        let hyperwm = HyperwmState::embedded(compositor);
        let fake = Rc::new(FakeOptions::default());
        *fake.set_by_user.borrow_mut() = vec!["decoration:glow:color"];
        let theme = theme();
        let _colors = WindowColors::with_options(&theme, &hyperwm, Box::new(fake.clone()));
        fake.values.borrow_mut().clear();
        let mut table = (*theme.scheme.get()).clone();
        let blue = Color::from_rgba8(1, 2, 3, 255);
        table.insert("primary".to_owned(), [blue, blue]);
        theme.scheme.set(Rc::new(table));
        let values = fake.values.borrow();
        assert_eq!(
            values.get("general:col.active_border").map(String::as_str),
            Some("rgba(010203ff)")
        );
        assert!(!values.contains_key("decoration:glow:color"));
    }
}
