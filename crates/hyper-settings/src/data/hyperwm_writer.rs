// hyper-shell, no QML counterpart: the writer of `hyperwm.lua` (the settings specification's sections 6.2 to 6.5, the
// API contracts' section C.2). The settings app never evaluates HyperWM's files; it resolves where a value is set from
// `j/configsources` and `j/configfiles` and edits the file losslessly with hypertk-luaedit (key rules `[':']` with
// dotted string keys, HyperWM's catalogue as the leaf oracle):
// - the app writes only the user's main file: the user's modules (`hyperwm.lua.d/`) rank above it, so a value they set
//   cannot be changed from the main file. A value set by a literal in the main file is replaced there; a winner in a
//   user module or in a helper file (anything but the main file itself) is locked with the reason "Set in <file>"
//   (the path relative to the configuration directory); a computed winner ("Set by code in <file>:<line>"), a
//   winner in a file outside the configuration directory, an unwritable or unparsable file, or one that failed to
//   load and keeps its last good settings, is locked with the reason;
// - a value from the mode overlay, the defaults, the built-ins or nowhere is inserted into the main file; a value
//   equal to what the chain gives below the main file removes the main file's field instead (no pinning); a reset
//   removes the main file's literal (a winner elsewhere stays locked);
// - a value changed at run time (`hyperctl keyword`) sits above the files: the file's winner is edited, and its value
//   applies after HyperWM's next reload;
// - HyperWM's reports describe its last reload, so between a write and the next report (always briefly, and until a
//   reload by hand with `misc:disable_autoreload`) they are older than the files: an option is resolved against the
//   file's current content (a statement at the reported line that no longer sets the option, or a literal the main
//   file already has, is what a second write finds), so that repeated writes edit the same literal instead of adding
//   statements or taking a change back for a no-op;
// - lists: an entry whose provenance is a literal table is edited in place; new entries are added after the last call
//   of the same function in the main file (after a later `remove`, `reset_list` or `unbind` there, which would drop
//   them otherwise); a literal entry of the main file is removed with its statement, an entry from the overlay or the
//   defaults, from code in the main file or from an uneditable file with `hyperwm.remove(<list>, <identity>)` in the
//   main file; an entry that a user module or a helper sets cannot be changed from the main file (the module ranks
//   above it, and a `remove` drops only lower entries), so it is locked with "Set in <file>"; a reorder moves the
//   entries' contents between their statements in one file (and is refused across files); a reset gives the
//   defaults' entries back: the main file's literal entries and its calls that drop entries of the list go (an entry
//   or a dropping call that a module sets, or an entry set by code, keeps it locked);
// - every write takes the `SettingsLock`, reads the file, edits, checks the edit with `luaedit::verify` and writes it
//   with `write_atomic`; a file that changed on disk meanwhile is read and resolved once more, and the edit applies
//   only when what it edits is still what was seen, otherwise "<file> changed on disk; your change was not saved"; a
//   list write that touches several files restores the files it already wrote when a later one fails.
// HyperWM reloads by itself through its own watcher; the store then reads the reports again and names the errors of
// the written statements ("Not applied: ...").
// The list half also writes HyperDE's services (`hyperde.lua`, an [`EditableList`]): there the report is the one of the
// settings app's own evaluation of HyperDE's files, and `hyperde.remove("services", { name = ... })` removes an entry
// from the defaults or from code.
//
// Owner: settings-core.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hypertk::dconf::Variant;
use hypertk::luaconf::paths::Locations;
use hypertk::luaconf::plan::LayerKind;
use hypertk::luaconf::report::{EntrySource, FileStatusReport, OptionSource, OriginReport};
use hypertk::luaconf::value::Value;
use hypertk::luaconf::write::{
    ContentHash, FileSnapshot, SettingsLock, WriteError, read_for_edit, write_atomic,
};
use hypertk::luaedit::{
    Arg, Document, Edit, EntryLookup, Literal, LiteralKind, Lookup, Placement, SettingQuery,
    StatementKind, StmtId, Style, ValueSite,
};
use hypertk::settings::writer::SAFE_MODE_REASON;

use crate::data::hyperwm::{
    CONFIG_CALLEE, HyperwmList, HyperwmOption, Leaves, OptionKind, entry_fields, entry_literal,
    entry_variant, field_literal, key_rules, option_literal, option_variant,
};
use crate::data::ipc::HyperwmReports;
use crate::data::store::StoreError;

/// How long a write waits for the settings lock.
const LOCK_TIMEOUT: Duration = Duration::from_secs(2);

/// Why a reorder across files is refused (the settings specification's section 6.3).
pub const REORDER_ONE_FILE: &str =
    "entries can be reordered only among the entries of one settings file";

/// What a write changed: the file and the lines of the statements it touched (HyperWM names a statement's errors by
/// the line of its call).
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    /// The file as planned.
    pub file: PathBuf,
    /// The lines of the touched statements in the new file.
    pub lines: RangeInclusive<u32>,
}

impl Written {
    /// Whether a `j/configerrors` line (`file:line: message`) names a written statement.
    pub fn names(&self, line: &str) -> bool {
        let file = self.file.to_string_lossy();
        let Some(rest) = line.strip_prefix(file.as_ref()) else {
            return false;
        };
        let Some(rest) = rest.strip_prefix(':') else {
            return false;
        };
        let number: String = rest.chars().take_while(char::is_ascii_digit).collect();
        number
            .parse::<u32>()
            .is_ok_and(|number| self.lines.contains(&number))
    }
}

/// A list the writer edits: one of HyperWM's lists, or HyperDE's services. `hyperde.lua` has the same entry calls,
/// provenance report and `remove`, so its list is written the same way, from the report of the settings app's own
/// evaluation instead of HyperWM's.
pub trait EditableList: std::fmt::Debug {
    /// The list's `KeyRef` id (`lists.window_rules`, `hyperde:services`).
    fn id(&self) -> String;
    /// The Lua name, as the reports name the list (`window_rules`, `services`).
    fn lua_name(&self) -> String;
    /// The function that adds an entry (`hyperwm.window_rule`, `hyperde.service`).
    fn function(&self) -> String;
    /// The function that removes entries by identity (`hyperwm.remove`, `hyperde.remove`).
    fn remove_function(&self) -> &'static str;
    /// The program's main file name, for messages (`hyperwm.lua`).
    fn file_name(&self) -> &'static str;
    /// An entry's fields as the report gives them, as the `a{sv}` dictionary the controls edit.
    fn entry_variant(&self, fields: &BTreeMap<String, Value>) -> Variant;

    /// The fields that name an entry, when entries are paired by them rather than by position (an entry keeps its
    /// statement while its identity stays); none by default.
    fn identity_fields(&self) -> &'static [&'static str] {
        &[]
    }

    /// The entry fields in the order a new call writes them (fields not named here follow, by name); none by default.
    fn field_names(&self) -> Vec<&'static str> {
        Vec::new()
    }

    /// The functions whose calls drop the list's earlier entries in the same file: `remove` and `reset_list` of the
    /// program's API (a new entry must come after them, or it is dropped as soon as it is written).
    fn removing_functions(&self) -> Vec<String> {
        let remove = self.remove_function();
        let reset = match remove.rsplit_once('.') {
            Some((global, _)) => format!("{global}.reset_list"),
            None => "reset_list".to_owned(),
        };
        vec![remove.to_owned(), reset]
    }
}

impl EditableList for HyperwmList {
    fn id(&self) -> String {
        HyperwmList::id(self)
    }

    fn lua_name(&self) -> String {
        HyperwmList::lua_name(self)
    }

    fn function(&self) -> String {
        HyperwmList::function(self)
    }

    fn remove_function(&self) -> &'static str {
        "hyperwm.remove"
    }

    fn file_name(&self) -> &'static str {
        "hyperwm.lua"
    }

    fn entry_variant(&self, fields: &BTreeMap<String, Value>) -> Variant {
        entry_variant(*self, fields)
    }

    fn field_names(&self) -> Vec<&'static str> {
        self.key.fields.iter().map(|field| field.name).collect()
    }

    fn removing_functions(&self) -> Vec<String> {
        let mut functions = vec!["hyperwm.remove".to_owned(), "hyperwm.reset_list".to_owned()];
        // `unbind` is `remove("binds", ...)`.
        if self.lua_name() == "binds" {
            functions.push("hyperwm.unbind".to_owned());
        }
        functions
    }
}

/// Why an entry has no statement the app can edit.
enum NoSite {
    /// A user module or a helper sets it: the main file cannot change it, so the write is refused with this reason.
    Elsewhere(String),
    /// Anything else (from the defaults, code in the main file, an uneditable file): the entry can still be dropped
    /// with a `remove` in the main file and replaced by a new call there.
    Other(String),
}

impl NoSite {
    fn reason(&self) -> &str {
        match self {
            NoSite::Elsewhere(reason) | NoSite::Other(reason) => reason,
        }
    }
}

/// Where an option's value can be written, read from the file as it is now.
enum Resolution {
    /// A literal in a user file: replaced there, or removed (a reset, or no pinning in the main file).
    Literal {
        base: FileSnapshot,
        doc: Document,
        site: ValueSite,
        /// The line of the statement (HyperWM names its errors by it).
        line: u32,
        /// The value the next item of the chain gives (what a removal leaves).
        next: Variant,
    },
    /// Nothing in the user's files sets it literally: a value goes into the main file.
    Insert {
        base: FileSnapshot,
        doc: Document,
        /// The value it has now (from the defaults or the built-in).
        current: Variant,
    },
}

/// What an option write edits, compared after a conflict: the change applies to the file's new content only when its
/// target is still the same.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// A literal: the file and the literal's text.
    Literal { file: PathBuf, text: String },
    /// An insertion into the main file.
    Insert,
}

/// The last literal a scan of a file found.
struct Found {
    site: ValueSite,
    line: u32,
}

/// One file's edit, ready to write.
struct Prepared {
    base: FileSnapshot,
    new: String,
    lines: RangeInclusive<u32>,
    target: Target,
    /// The option's value after the write.
    after: Variant,
}

/// The strongest write of an option from a file and the value the next item of its chain gives. A value changed at
/// run time is above the files and not part of them (the file's value applies after a reload), so it is skipped.
fn file_winner(source: &OptionSource) -> Option<(&Value, &OriginReport, Option<&Value>)> {
    let mut items = std::iter::once((&source.value, &source.origin))
        .chain(source.chain.iter().map(|item| (&item.value, &item.origin)))
        .filter(|(_, origin)| origin.layer != LayerKind::Runtime);
    let (value, origin) = items.next()?;
    Some((value, origin, items.next().map(|(value, _)| value)))
}

/// An option's key path in `hyperwm.lua` (`general.col.active_border` is `general`, `col`, `active_border`).
fn option_path(option: &HyperwmOption) -> Vec<String> {
    option.id.split('.').map(str::to_owned).collect()
}

/// The literal of `value` for a site of `kind`: like [`option_literal`], but a colour or an integral decimal written
/// as a number stays a number (hypertk-luaedit keeps a hexadecimal numeral's style).
fn site_literal(option: &HyperwmOption, value: &Variant, kind: LiteralKind) -> Option<Literal> {
    let int = crate::data::schema::integer_of(value).and_then(|i| i64::try_from(i).ok());
    match (&option.kind, kind) {
        (OptionKind::Color, LiteralKind::Int) => int.map(Literal::Int),
        (OptionKind::Float { .. }, LiteralKind::Int) => match value.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 9.0e15 => Some(Literal::Int(f as i64)),
            _ => option_literal(option, value),
        },
        _ => option_literal(option, value),
    }
}

/// The writer of `hyperwm.lua` (module documentation).
#[derive(Clone, Debug)]
pub struct HyperwmWriter {
    locations: Locations,
}

impl HyperwmWriter {
    /// The writer under `locations` (the settings lock's place).
    pub fn new(locations: Locations) -> HyperwmWriter {
        HyperwmWriter { locations }
    }

    /// `path` as people read it: relative to HyperWM's configuration directory when inside it.
    pub fn display_path(&self, reports: &HyperwmReports, path: &Path) -> String {
        let dir = &reports.files.config_dir;
        let relative = path
            .strip_prefix(dir)
            .ok()
            .map(Path::to_path_buf)
            .or_else(|| {
                let real = std::fs::canonicalize(dir).ok()?;
                path.strip_prefix(real).ok().map(Path::to_path_buf)
            });
        match relative {
            Some(relative) if !relative.as_os_str().is_empty() => relative.display().to_string(),
            _ => path.display().to_string(),
        }
    }

    /// Whether `path` lies in the user's layer: inside the configuration directory, or the main file (an override)
    /// and its module directory.
    fn is_user_path(&self, reports: &HyperwmReports, path: &Path) -> bool {
        let under = |dir: &Path| {
            path.starts_with(dir)
                || std::fs::canonicalize(dir).is_ok_and(|real| path.starts_with(real))
        };
        let main = &reports.files.main_file;
        let mut module_dir = main.clone().into_os_string();
        module_dir.push(".d");
        under(&reports.files.config_dir) || path == main || under(Path::new(&module_dir))
    }

    /// Whether `path` is the user's main file itself (not a module and not a helper that a file requires).
    fn is_main_file(&self, reports: &HyperwmReports, path: &Path) -> bool {
        let main = &reports.files.main_file;
        path == main
            || std::fs::canonicalize(main).is_ok_and(|real| path == real)
            || std::fs::canonicalize(path).is_ok_and(|real| real == *main)
    }

    /// The lock reason of an option that a user module or a helper (`file`, not the main file) sets at `line`: "Set
    /// in <file>" for a literal, "Set by code in <file>:<line>" for a computed value. `None` when the file no longer
    /// sets the option (HyperWM's report is older than the file), so that the value below applies.
    fn elsewhere_reason(
        &self,
        file: &Path,
        line: u32,
        display: &str,
        option: &HyperwmOption,
    ) -> Option<String> {
        let set_in = || Some(format!("Set in {display}"));
        let Ok(base) = read_for_edit(file) else {
            return set_in();
        };
        let Ok(doc) = Document::parse_bytes(base.bytes) else {
            return set_in();
        };
        let path = option_path(option);
        let rules = key_rules();
        let query = SettingQuery {
            line,
            callee: CONFIG_CALLEE,
            path: &path,
            rules: &rules,
            leaves: &Leaves,
        };
        match doc.find_setting(&query) {
            Lookup::Literal(_) => set_in(),
            Lookup::Computed { .. } | Lookup::Ambiguous { .. } => {
                Some(format!("Set by code in {display}:{line}"))
            }
            Lookup::NotInStatement { .. } | Lookup::NoStatement => {
                self.scan(&doc, option).and_then(|_| set_in())
            }
        }
    }

    /// The status of a planned file, by path.
    fn status_of<'r>(
        &self,
        reports: &'r HyperwmReports,
        path: &Path,
    ) -> Option<&'r hypertk::luaconf::report::FileReport> {
        reports.files.files.iter().find(|file| file.path == path)
    }

    /// Why an existing user file cannot take an edit, if it cannot.
    fn file_lock(&self, reports: &HyperwmReports, path: &Path) -> Option<String> {
        let display = self.display_path(reports, path);
        if !self.is_user_path(reports, path) {
            return Some(format!(
                "set in {display}, outside the configuration directory"
            ));
        }
        if let Some(file) = self.status_of(reports, path)
            && file.status == FileStatusReport::ReusedLastGood
        {
            let error = file
                .error
                .as_ref()
                .map_or_else(String::new, |error| format!(" ({error})"));
            return Some(format!(
                "{display} failed to load{error}; its last good settings are kept until it is fixed"
            ));
        }
        None
    }

    /// Why the main file cannot take an insertion, if it cannot.
    fn main_lock(&self, reports: &HyperwmReports) -> Option<String> {
        let main = &reports.files.main_file;
        let failing = reports
            .files
            .files
            .iter()
            .filter(|file| file.layer == LayerKind::Main)
            .find(|file| file.status != FileStatusReport::Ok)?;
        let error = failing
            .error
            .as_ref()
            .map_or_else(String::new, |error| format!(" ({error})"));
        Some(format!(
            "{} failed to load{error}; fix it first",
            self.display_path(reports, main)
        ))
    }

    /// Reads a file for an edit and checks that it can be written.
    fn read(
        &self,
        reports: &HyperwmReports,
        path: &Path,
    ) -> Result<(FileSnapshot, Document), String> {
        let display = self.display_path(reports, path);
        let base =
            read_for_edit(path).map_err(|error| format!("{display} cannot be read: {error}"))?;
        let writable = if base.exists {
            rustix::fs::access(&base.target, rustix::fs::Access::WRITE_OK).is_ok()
        } else {
            match base.target.parent() {
                Some(dir) if dir.exists() => {
                    rustix::fs::access(dir, rustix::fs::Access::WRITE_OK).is_ok()
                }
                _ => true,
            }
        };
        if !writable {
            return Err(format!("{display} cannot be edited (no write access)"));
        }
        let doc = Document::parse_bytes(base.bytes.clone())
            .map_err(|error| format!("{display} cannot be edited: {error}"))?;
        Ok((base, doc))
    }

    /// The last top-level `hyperwm.config{...}` statement of a file that sets the option with a literal (Lua's last
    /// write wins). Statements that set it by code are not candidates: when one of them wins, HyperWM reports it.
    fn scan(&self, doc: &Document, option: &HyperwmOption) -> Option<Found> {
        let path = option_path(option);
        let rules = key_rules();
        doc.statements().iter().rev().find_map(|statement| {
            let StatementKind::Call { callee, .. } = &statement.kind else {
                return None;
            };
            if callee != CONFIG_CALLEE {
                return None;
            }
            let query = SettingQuery {
                line: statement.first_line,
                callee: CONFIG_CALLEE,
                path: &path,
                rules: &rules,
                leaves: &Leaves,
            };
            match doc.find_setting(&query) {
                Lookup::Literal(site) => Some(Found {
                    site,
                    line: statement.first_line,
                }),
                _ => None,
            }
        })
    }

    /// Resolves where an option's value is written (module documentation): the reported winner's literal, a literal
    /// the files have now, or an insertion into the main file; the lock reason otherwise.
    fn resolve(
        &self,
        reports: &HyperwmReports,
        option: &HyperwmOption,
    ) -> Result<Resolution, String> {
        if reports.files.safe_mode || self.locations.safe_mode {
            return Err(SAFE_MODE_REASON.to_owned());
        }
        let as_variant = |value: Option<&Value>| {
            value
                .and_then(|value| option_variant(option, value))
                .unwrap_or_else(|| option.default.clone())
        };
        let winner = reports
            .sources
            .options
            .iter()
            .find(|source| source.key == option.id)
            .and_then(file_winner);
        let mut current = as_variant(winner.map(|(value, ..)| value));
        if let Some((_, origin, next)) = winner
            && matches!(origin.layer, LayerKind::Main | LayerKind::Module)
        {
            let next = as_variant(next);
            let Some(file) = origin.file.clone() else {
                return Err("Set by code".to_owned());
            };
            if let Some(reason) = self.file_lock(reports, &file) {
                return Err(reason);
            }
            let display = self.display_path(reports, &file);
            let Some(line) = origin.line else {
                return Err(format!("Set by code in {display}"));
            };
            let path = option_path(option);
            let rules = key_rules();
            if !self.is_main_file(reports, &file) {
                // A user module (or a helper) ranks above the main file: writing the main file would not change the
                // effective value, so the key is locked, unless the file no longer sets it (a stale report).
                if let Some(reason) = self.elsewhere_reason(&file, line, &display, option) {
                    return Err(reason);
                }
                current = next;
            } else {
                let (base, doc) = self.read(reports, &file)?;
                let query = SettingQuery {
                    line,
                    callee: CONFIG_CALLEE,
                    path: &path,
                    rules: &rules,
                    leaves: &Leaves,
                };
                match doc.find_setting(&query) {
                    Lookup::Literal(site) => {
                        return Ok(Resolution::Literal {
                            base,
                            doc,
                            site,
                            line,
                            next,
                        });
                    }
                    Lookup::Computed { .. } | Lookup::Ambiguous { .. } => {
                        return Err(format!("Set by code in {display}:{line}"));
                    }
                    Lookup::NotInStatement { .. } | Lookup::NoStatement => {
                        // The file changed since HyperWM read it (a write not reloaded yet, an editor): its last literal
                        // statement that sets the option is the winner now; without one the next value applies.
                        if let Some(found) = self.scan(&doc, option) {
                            return Ok(Resolution::Literal {
                                base,
                                doc,
                                site: found.site,
                                line: found.line,
                                next,
                            });
                        }
                        current = next;
                    }
                }
            }
        }
        // Into the main file; a literal the main file has already (written since HyperWM's last report, or one HyperWM
        // refused) is edited there instead of adding a second one.
        if let Some(reason) = self.main_lock(reports) {
            return Err(reason);
        }
        let (base, doc) = self.read(reports, &reports.files.main_file)?;
        Ok(match self.scan(&doc, option) {
            Some(found) => Resolution::Literal {
                base,
                doc,
                site: found.site,
                line: found.line,
                next: current,
            },
            None => Resolution::Insert { base, doc, current },
        })
    }

    /// Why an option cannot be written now (`None`: it can).
    pub fn lock_reason(&self, reports: &HyperwmReports, option: &HyperwmOption) -> Option<String> {
        self.resolve(reports, option).err()
    }

    /// The edit of one option in its file (`None`: nothing to write).
    fn prepare_option(
        &self,
        reports: &HyperwmReports,
        option: &HyperwmOption,
        value: Option<&Variant>,
    ) -> Result<Option<Prepared>, StoreError> {
        let locked = |reason: String| StoreError::Locked {
            key: option.id.clone(),
            reason,
        };
        let unwritable = |value: &Variant| {
            StoreError::Invalid(format!(
                "{} cannot be written to hyperwm.lua",
                value.print(true)
            ))
        };
        match self.resolve(reports, option).map_err(locked)? {
            Resolution::Literal {
                base,
                doc,
                site,
                line,
                next,
            } => {
                let file = base.path.clone();
                let edit_error = |error: hypertk::luaedit::EditError| {
                    locked(format!(
                        "{} cannot be edited: {error}",
                        self.display_path(reports, &file)
                    ))
                };
                let replaced = value.and_then(|value| {
                    let literal = site_literal(option, value, site.kind)?;
                    Some(doc.replace_value(&site, &literal).map_err(edit_error))
                });
                // The literal there already says it: nothing to write (also where no pinning would remove it).
                if let Some(Ok(edit)) = &replaced
                    && doc.text().get(edit.span.start..edit.span.end) == Some(edit.text.as_str())
                {
                    return Ok(None);
                }
                let (edit, after) = match value {
                    None => (doc.remove_field(&site).map_err(edit_error)?, next),
                    Some(value) if *value == next => {
                        (doc.remove_field(&site).map_err(edit_error)?, next)
                    }
                    Some(value) => (replaced.ok_or_else(|| unwritable(value))??, value.clone()),
                };
                let target = Target::Literal {
                    file: file.clone(),
                    text: doc
                        .text()
                        .get(site.value.start..site.value.end)
                        .unwrap_or_default()
                        .to_owned(),
                };
                self.finish(base, &doc, &[edit], Some(line), target, after)
                    .map(Some)
            }
            Resolution::Insert { base, doc, current } => {
                // A reset, or the value from the defaults or the built-in already: nothing to write (no pinning).
                let Some(value) = value else {
                    return Ok(None);
                };
                if current == *value {
                    return Ok(None);
                }
                let literal = option_literal(option, value).ok_or_else(|| unwritable(value))?;
                let edit = doc
                    .insert_setting(
                        CONFIG_CALLEE,
                        &option_path(option),
                        &literal,
                        &key_rules(),
                        &Leaves,
                    )
                    .map_err(|error| {
                        locked(format!(
                            "cannot insert into {}: {error}",
                            self.display_path(reports, &base.path)
                        ))
                    })?;
                self.finish(base, &doc, &[edit], None, Target::Insert, value.clone())
                    .map(Some)
            }
        }
    }

    /// Applies edits to a document and checks them; the lines are those of the statements around the edits in the
    /// new text (or `line` when given).
    fn finish(
        &self,
        base: FileSnapshot,
        doc: &Document,
        edits: &[Edit],
        line: Option<u32>,
        target: Target,
        after: Variant,
    ) -> Result<Prepared, StoreError> {
        let old = doc.text();
        let new = doc.apply(edits).map_err(|error| {
            StoreError::Io(format!("the edit failed: {error}; nothing was saved"))
        })?;
        hypertk::luaedit::verify(old, &new, edits).map_err(|error| {
            StoreError::Io(format!(
                "the edit failed verification ({error}); nothing was saved"
            ))
        })?;
        let lines = statement_lines(&new, edits, line);
        Ok(Prepared {
            base,
            new,
            lines,
            target,
            after,
        })
    }

    /// Writes (`Some`) or resets (`None`) an option; `Ok(None)` when nothing had to change, else what was written and
    /// the value the option has after HyperWM's reload (shown until then).
    pub fn write_option(
        &self,
        reports: &HyperwmReports,
        option: &HyperwmOption,
        value: Option<&Variant>,
    ) -> Result<Option<(Written, Variant)>, StoreError> {
        // Refusals and no-ops need neither the lock nor a write.
        if self.prepare_option(reports, option, value)?.is_none() {
            return Ok(None);
        }
        let lock = SettingsLock::acquire(&self.locations, LOCK_TIMEOUT)
            .map_err(|error| StoreError::Io(format!("{error}; nothing was saved")))?;
        let Some(prepared) = self.prepare_option(reports, option, value)? else {
            return Ok(None);
        };
        let file = prepared.base.path.clone();
        #[cfg(test)]
        tests::before_write(&file);
        match write_atomic(&lock, &prepared.base, prepared.new.as_bytes()) {
            Ok(_) => Ok(Some(written_of(prepared))),
            Err(WriteError::Conflict { .. }) => {
                // Spec 6.4: read and resolve once more; the change applies only while its target is unchanged.
                log::info!(
                    "settings: {} changed on disk while it was written; resolving again",
                    self.display_path(reports, &file)
                );
                let conflict = || StoreError::Conflict(self.display_path(reports, &file));
                let retry = match self.prepare_option(reports, option, value) {
                    Ok(Some(retry)) if retry.target == prepared.target => retry,
                    // The file has the value already.
                    Ok(None) => return Ok(None),
                    _ => return Err(conflict()),
                };
                match write_atomic(&lock, &retry.base, retry.new.as_bytes()) {
                    Ok(_) => Ok(Some(written_of(retry))),
                    Err(WriteError::Conflict { .. }) => Err(conflict()),
                    Err(error) => Err(StoreError::Io(format!("{error}; nothing was saved"))),
                }
            }
            Err(error) => Err(StoreError::Io(format!("{error}; nothing was saved"))),
        }
    }

    /// The entries of a list as `j/configsources` reports them, in their assembled order.
    pub fn entries<'r>(
        reports: &'r HyperwmReports,
        list: &dyn EditableList,
    ) -> Vec<&'r EntrySource> {
        let name = list.lua_name();
        let mut entries: Vec<&EntrySource> = reports
            .sources
            .lists
            .iter()
            .filter(|entry| entry.list == name)
            .collect();
        entries.sort_by_key(|entry| entry.index);
        entries
    }

    /// Writes a list: the difference between its entries now and `wanted` becomes edits of literal entries, new
    /// calls in the main file and removals (module documentation). Returns what was written.
    pub fn write_list(
        &self,
        reports: &HyperwmReports,
        list: &dyn EditableList,
        wanted: &[Variant],
    ) -> Result<Vec<Written>, StoreError> {
        if reports.files.safe_mode || self.locations.safe_mode {
            return Err(StoreError::Locked {
                key: list.id(),
                reason: SAFE_MODE_REASON.to_owned(),
            });
        }
        let current = HyperwmWriter::entries(reports, list);
        let now: Vec<Variant> = current
            .iter()
            .map(|entry| normalized(&list.entry_variant(&entry.fields)))
            .collect();
        let wanted: Vec<Variant> = wanted.iter().map(normalized).collect();
        if now == wanted {
            return Ok(Vec::new());
        }
        let identity = list.identity_fields();
        let (steps, reorder) = match reordered(&now, &wanted) {
            Some(steps) => (steps, true),
            None if !identity.is_empty() => (diff_by_identity(&now, &wanted, identity), false),
            None => (diff(&now, &wanted), false),
        };
        let input = ListInput {
            reports,
            list,
            current: &current,
            wanted: &wanted,
            steps: &steps,
            reorder,
        };
        let lock = SettingsLock::acquire(&self.locations, LOCK_TIMEOUT)
            .map_err(|error| StoreError::Io(format!("{error}; nothing was saved")))?;
        let first = self.plan_list(&input, None)?;
        let path = match self.commit_files(reports, &lock, first.files) {
            Ok(written) => return Ok(written),
            Err(CommitError::Failed(error)) => return Err(error),
            Err(CommitError::Conflict(path)) => path,
        };
        // Spec 6.4: read and resolve once more; the change applies only while the entries it edits are unchanged.
        log::info!(
            "settings: {} changed on disk while it was written; resolving again",
            self.display_path(reports, &path)
        );
        let conflict = |path: &Path| StoreError::Conflict(self.display_path(reports, path));
        let Ok(retry) = self.plan_list(&input, Some(&first.sites)) else {
            return Err(conflict(&path));
        };
        match self.commit_files(reports, &lock, retry.files) {
            Ok(written) => Ok(written),
            Err(CommitError::Failed(error)) => Err(error),
            Err(CommitError::Conflict(path)) => Err(conflict(&path)),
        }
    }

    /// Resets a list to what the defaults give (the reset of spec 6.2, for a list): the literal entries of the user's
    /// files are removed with their statements, and so are the user's top-level calls that drop entries of the list
    /// (`remove` and `reset_list` naming it, `unbind` for binds). An entry set by code or in a file the app cannot
    /// edit keeps the list as it is ([`StoreError::Locked`] with the reason). Returns what was written and the entries
    /// of the defaults as the report shows them (entries the user's calls dropped come back with the next
    /// evaluation).
    pub fn reset_list(
        &self,
        reports: &HyperwmReports,
        list: &dyn EditableList,
    ) -> Result<(Vec<Written>, Vec<Variant>), StoreError> {
        let locked = |reason: String| StoreError::Locked {
            key: list.id(),
            reason,
        };
        if reports.files.safe_mode || self.locations.safe_mode {
            return Err(locked(SAFE_MODE_REASON.to_owned()));
        }
        let current = HyperwmWriter::entries(reports, list);
        let lock = SettingsLock::acquire(&self.locations, LOCK_TIMEOUT)
            .map_err(|error| StoreError::Io(format!("{error}; nothing was saved")))?;
        let mut files: BTreeMap<PathBuf, FileEdit> = BTreeMap::new();
        let mut lines: BTreeMap<PathBuf, Vec<u32>> = BTreeMap::new();
        let mut kept = Vec::new();
        for entry in &current {
            if matches!(entry.origin.layer, LayerKind::Main | LayerKind::Module) {
                let site = self
                    .entry_site(reports, &mut files, list, entry)
                    .map_err(|error| locked(error.reason().to_owned()))?;
                lines.entry(site.file).or_default().push(site.line);
            } else {
                kept.push(normalized(&list.entry_variant(&entry.fields)));
            }
        }
        let mut dropping: Vec<PathBuf> = Vec::new();
        for file in &reports.files.files {
            if !matches!(file.layer, LayerKind::Main | LayerKind::Module) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&file.path) else {
                continue;
            };
            let Ok(doc) = Document::parse(text) else {
                continue;
            };
            if drop_statements(&doc, list).is_empty() {
                continue;
            }
            if let Some(reason) = self.file_lock(reports, &file.path) {
                return Err(locked(reason));
            }
            if !self.is_main_file(reports, &file.path) {
                // A module's own `remove` or `reset_list` cannot be taken out from the main file.
                return Err(locked(format!(
                    "Set in {}",
                    self.display_path(reports, &file.path)
                )));
            }
            dropping.push(file.path.clone());
        }
        for (file, mut file_lines) in lines {
            // From the bottom up, so that the reported lines stay right.
            file_lines.sort_unstable_by_key(|line| std::cmp::Reverse(*line));
            let file_edit = self.file_edit(reports, &mut files, &file)?;
            for line in file_lines {
                file_edit.remove_entry(list, line)?;
            }
        }
        for file in dropping {
            self.file_edit(reports, &mut files, &file)?
                .remove_drops(list)?;
        }
        let written = match self.commit_files(reports, &lock, files) {
            Ok(written) => written,
            Err(CommitError::Failed(error)) => return Err(error),
            Err(CommitError::Conflict(path)) => {
                return Err(StoreError::Conflict(self.display_path(reports, &path)));
            }
        };
        Ok((written, kept))
    }

    /// The edits of a list write, per file; with `expected` (a second try after a conflict), refused as a conflict
    /// when an entry's statement is not the one the first try edited.
    fn plan_list(
        &self,
        input: &ListInput<'_>,
        expected: Option<&BTreeMap<usize, Option<Site>>>,
    ) -> Result<ListPlan, StoreError> {
        let ListInput {
            reports,
            list,
            current,
            wanted,
            steps,
            reorder,
        } = *input;
        let locked = |reason: String| StoreError::Locked {
            key: list.id(),
            reason,
        };
        let main = reports.files.main_file.clone();
        let mut files: BTreeMap<PathBuf, FileEdit> = BTreeMap::new();
        let mut sites: BTreeMap<usize, Option<Site>> = BTreeMap::new();
        // The edits per file: edits and removals of literal entries from the bottom up (so that the reported lines
        // stay right), then the appended calls and removals in the main file.
        let mut ops: BTreeMap<PathBuf, Vec<(u32, Option<usize>)>> = BTreeMap::new();
        // The calls that add entries, and the `hyperwm.remove` statements, which go before them (a remove drops the
        // earlier entries of its identity in the same file, so an entry that replaces one must come after it).
        let mut appended: Vec<String> = Vec::new();
        let mut removes: Vec<String> = Vec::new();
        let mut removals: Vec<usize> = Vec::new();
        for step in steps {
            match *step {
                Step::Edit(old, new) => {
                    let site = self.entry_site(reports, &mut files, list, current[old]);
                    match &site {
                        Ok(site) => ops
                            .entry(site.file.clone())
                            .or_default()
                            .push((site.line, Some(new))),
                        Err(NoSite::Elsewhere(reason)) => return Err(locked(reason.clone())),
                        Err(error) if reorder => {
                            return Err(locked(format!("{}: {REORDER_ONE_FILE}", error.reason())));
                        }
                        Err(_) => {
                            removals.push(old);
                            appended.push(self.call_code(list, &wanted[new])?);
                        }
                    }
                    sites.insert(old, site.ok());
                }
                Step::Remove(old) => removals.push(old),
                Step::Add(new) => appended.push(self.call_code(list, &wanted[new])?),
            }
        }
        if reorder && ops.len() > 1 {
            return Err(locked(REORDER_ONE_FILE.to_owned()));
        }
        for old in removals {
            let entry = current[old];
            let site = match sites.get(&old) {
                Some(known) => known.clone(),
                None => {
                    let site = match self.entry_site(reports, &mut files, list, entry) {
                        Ok(site) => Some(site),
                        Err(NoSite::Elsewhere(reason)) => return Err(locked(reason)),
                        Err(NoSite::Other(_)) => None,
                    };
                    sites.insert(old, site.clone());
                    site
                }
            };
            match site {
                Some(site) => ops.entry(site.file).or_default().push((site.line, None)),
                None => removes.push(remove_code(list, entry).ok_or_else(|| {
                    locked(format!(
                        "an entry of {} without an identity cannot be removed here; give it a name",
                        list.lua_name()
                    ))
                })?),
            }
        }
        if let Some(expected) = expected
            && *expected != sites
        {
            // The caller names the file that changed.
            return Err(StoreError::Conflict(self.display_path(reports, &main)));
        }
        for (file, mut file_ops) in ops {
            file_ops.sort_by_key(|op| std::cmp::Reverse(op.0));
            let file_edit = self.file_edit(reports, &mut files, &file)?;
            for (line, op) in file_ops {
                match op {
                    Some(new) => file_edit.edit_entry(list, line, &wanted[new])?,
                    None => file_edit.remove_entry(list, line)?,
                }
            }
        }
        if !appended.is_empty() || !removes.is_empty() {
            if let Some(reason) = self.main_lock(reports) {
                return Err(locked(reason));
            }
            let code: Vec<String> = removes.into_iter().chain(appended).collect();
            let file_edit = self.file_edit(reports, &mut files, &main)?;
            file_edit.append(list, &code.join("\n"))?;
        }
        Ok(ListPlan { files, sites })
    }

    /// Writes every changed file under `lock`; when one fails, the files written before it get their old content back.
    fn commit_files(
        &self,
        reports: &HyperwmReports,
        lock: &SettingsLock,
        files: BTreeMap<PathBuf, FileEdit>,
    ) -> Result<Vec<Written>, CommitError> {
        let mut done: Vec<(Written, FileEdit, ContentHash)> = Vec::new();
        for (path, edit) in files {
            if edit.doc.text() == edit.base_text {
                continue;
            }
            #[cfg(test)]
            tests::before_write(&path);
            match write_atomic(lock, &edit.base, edit.doc.text().as_bytes()) {
                Ok(hash) => {
                    let written = Written {
                        file: path,
                        lines: edit.lines(),
                    };
                    done.push((written, edit, hash));
                }
                Err(error) => {
                    roll_back(lock, &done);
                    return Err(match error {
                        WriteError::Conflict { .. } => CommitError::Conflict(path),
                        error => CommitError::Failed(StoreError::Io(format!(
                            "{}: {error}; nothing was saved",
                            self.display_path(reports, &path)
                        ))),
                    });
                }
            }
        }
        Ok(done.into_iter().map(|(written, ..)| written).collect())
    }

    /// The literal list entry the app can edit (its file, line and statement text); the reason it cannot otherwise.
    fn entry_site(
        &self,
        reports: &HyperwmReports,
        files: &mut BTreeMap<PathBuf, FileEdit>,
        list: &dyn EditableList,
        entry: &EntrySource,
    ) -> Result<Site, NoSite> {
        if !matches!(entry.origin.layer, LayerKind::Main | LayerKind::Module) {
            return Err(NoSite::Other("from the defaults".to_owned()));
        }
        let Some(file) = entry.origin.file.clone() else {
            return Err(if entry.origin.layer == LayerKind::Module {
                NoSite::Elsewhere("Set by code".to_owned())
            } else {
                NoSite::Other("set by code".to_owned())
            });
        };
        if let Some(reason) = self.file_lock(reports, &file) {
            return Err(NoSite::Other(reason));
        }
        if !self.is_main_file(reports, &file) {
            // A user module or a helper ranks above the main file, and a `remove` there drops only lower entries:
            // nothing the main file says changes this entry.
            return Err(NoSite::Elsewhere(
                self.elsewhere_entry_reason(reports, list, entry, &file),
            ));
        }
        if entry.has_callback {
            return Err(NoSite::Other("has a Lua function".to_owned()));
        }
        let line = entry
            .origin
            .line
            .ok_or_else(|| NoSite::Other("set by code".to_owned()))?;
        let edit = self
            .file_edit(reports, files, &file)
            .map_err(|error| NoSite::Other(error.to_string()))?;
        match edit.doc.find_entry(line, &list.function()) {
            EntryLookup::Literal(site) => {
                let text = edit
                    .doc
                    .statements()
                    .get(site.stmt.0 as usize)
                    .and_then(|statement| {
                        edit.doc
                            .text()
                            .get(statement.span.start..statement.span.end)
                    })
                    .unwrap_or_default()
                    .to_owned();
                Ok(Site { file, line, text })
            }
            _ => Err(NoSite::Other(format!(
                "Set by code in {}:{line}",
                self.display_path(reports, &file)
            ))),
        }
    }

    /// The lock reason of an entry that a user module or a helper (`file`) sets: "Set in <file>" for a literal
    /// statement, "Set by code in <file>:<line>" for the rest.
    fn elsewhere_entry_reason(
        &self,
        reports: &HyperwmReports,
        list: &dyn EditableList,
        entry: &EntrySource,
        file: &Path,
    ) -> String {
        let display = self.display_path(reports, file);
        let literal = !entry.has_callback
            && entry.origin.line.is_some_and(|line| {
                read_for_edit(file)
                    .ok()
                    .and_then(|base| Document::parse_bytes(base.bytes).ok())
                    .is_some_and(|doc| {
                        matches!(
                            doc.find_entry(line, &list.function()),
                            EntryLookup::Literal(_)
                        )
                    })
            });
        match (literal, entry.origin.line) {
            (false, Some(line)) => format!("Set by code in {display}:{line}"),
            (false, None) => format!("Set by code in {display}"),
            (true, _) => format!("Set in {display}"),
        }
    }

    /// The file's pending edit, read once.
    fn file_edit<'f>(
        &self,
        reports: &HyperwmReports,
        files: &'f mut BTreeMap<PathBuf, FileEdit>,
        path: &Path,
    ) -> Result<&'f mut FileEdit, StoreError> {
        if !files.contains_key(path) {
            let (base, doc) = self
                .read(reports, path)
                .map_err(|reason| StoreError::Locked {
                    key: path.display().to_string(),
                    reason,
                })?;
            files.insert(
                path.to_owned(),
                FileEdit {
                    base_text: doc.text().to_owned(),
                    base,
                    doc,
                    touched: Vec::new(),
                },
            );
        }
        Ok(files.get_mut(path).expect("inserted above"))
    }

    /// The call that adds an entry.
    fn call_code(&self, list: &dyn EditableList, entry: &Variant) -> Result<String, StoreError> {
        let literal = entry_literal(&in_field_order(list, entry)).ok_or_else(|| {
            StoreError::Invalid(format!(
                "an entry of {} cannot be written to {}",
                list.lua_name(),
                list.file_name()
            ))
        })?;
        let style = Style {
            inline_tables: true,
            ..Style::default()
        };
        Ok(format!("{}{}", list.function(), literal.render(&style)))
    }
}

/// An `a{sv}` entry with its fields in the list's order (the fields it does not name after them, by name).
fn in_field_order(list: &dyn EditableList, entry: &Variant) -> Variant {
    let order = list.field_names();
    let mut fields = entry_fields(entry);
    fields.sort_by(|a, b| {
        let rank = |name: &str| order.iter().position(|known| *known == name);
        match (rank(&a.0), rank(&b.0)) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.0.cmp(&b.0),
        }
    });
    Variant::Array(
        hypertk::dconf::VariantType::new("{sv}").expect("{sv} is a type"),
        fields
            .into_iter()
            .map(|(name, value)| {
                Variant::DictEntry(
                    Box::new(Variant::String(name)),
                    Box::new(Variant::Variant(Box::new(value))),
                )
            })
            .collect(),
    )
}

/// Where new calls of a list go in `doc`: after the last top-level call of the list's function, unless a call that
/// drops earlier entries of the list (`remove`, `reset_list`) comes later, then after the last of those; at the end
/// when the file has neither.
fn append_placement(doc: &Document, list: &dyn EditableList) -> Placement {
    let start_of_last = |callee: &str| {
        let id = doc.last_call(callee)?;
        doc.statements()
            .iter()
            .find(|statement| statement.id == id)
            .map(|statement| statement.span.start)
    };
    let function = list.function();
    let last_add = start_of_last(&function);
    let last_drop = list
        .removing_functions()
        .into_iter()
        .filter_map(|callee| Some((start_of_last(&callee)?, callee)))
        .max_by_key(|(start, _)| *start);
    match (last_add, last_drop) {
        (Some(add), Some((drop, callee))) if drop > add => Placement::AfterLastCallOf(callee),
        (Some(_), _) => Placement::AfterLastCallOf(function),
        (None, _) => Placement::End,
    }
}

/// The top-level calls of `doc` that drop entries of `list`, in file order: `remove` and `reset_list` whose first
/// argument is a string naming the list (its Lua name, dashed alias or the singular of its function), and any other
/// removing function of the list (`unbind` for binds).
fn drop_statements(doc: &Document, list: &dyn EditableList) -> Vec<StmtId> {
    let functions = list.removing_functions();
    let lua_name = list.lua_name();
    let function = list.function();
    let singular = function.rsplit('.').next().unwrap_or_default();
    let names_list = |arg: &Arg| -> bool {
        let Arg::Other(span) = arg else {
            return false;
        };
        let Some(text) = doc.text().get(span.start..span.end) else {
            return false;
        };
        let text = text.trim_start();
        let Some(quote) = text.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            return false;
        };
        let Some((name, _)) = text[1..].split_once(quote) else {
            return false;
        };
        let name = name.replace('-', "_");
        !name.contains('\\') && (name == lua_name || name == singular)
    };
    doc.statements()
        .iter()
        .filter_map(|statement| match &statement.kind {
            StatementKind::Call { callee, arg } if functions.contains(callee) => {
                let named = callee.ends_with(".remove") || callee.ends_with(".reset_list");
                (!named || names_list(arg)).then_some(statement.id)
            }
            _ => None,
        })
        .collect()
}

/// What a written option reports.
fn written_of(prepared: Prepared) -> (Written, Variant) {
    (
        Written {
            file: prepared.base.path,
            lines: prepared.lines,
        },
        prepared.after,
    )
}

/// Puts back the old content of files a failed list write already wrote (when they still hold what it wrote).
fn roll_back(lock: &SettingsLock, done: &[(Written, FileEdit, ContentHash)]) {
    for (written, edit, hash) in done.iter().rev() {
        let path = &written.file;
        let now = match read_for_edit(path) {
            Ok(now) if now.hash == *hash => now,
            Ok(_) => {
                log::error!(
                    "settings: {} changed again and keeps a partial list change",
                    path.display()
                );
                continue;
            }
            Err(error) => {
                log::error!("settings: cannot restore {}: {error}", path.display());
                continue;
            }
        };
        let result = if edit.base.exists {
            write_atomic(lock, &now, edit.base_text.as_bytes()).map(|_| ())
        } else {
            std::fs::remove_file(&now.target).map_err(|source| WriteError::Io {
                path: path.clone(),
                source,
            })
        };
        if let Err(error) = result {
            log::error!("settings: cannot restore {}: {error}", path.display());
        }
    }
}

/// Why a list write did not write.
enum CommitError {
    /// A file changed on disk since it was read (the files written before it were restored).
    Conflict(PathBuf),
    /// Anything else (final; the files written before it were restored).
    Failed(StoreError),
}

/// A literal list entry: its file, line and statement text (compared after a conflict).
#[derive(Clone, Debug, PartialEq)]
struct Site {
    file: PathBuf,
    line: u32,
    text: String,
}

/// What a list write starts from.
#[derive(Clone, Copy)]
struct ListInput<'a> {
    reports: &'a HyperwmReports,
    list: &'a dyn EditableList,
    current: &'a [&'a EntrySource],
    wanted: &'a [Variant],
    steps: &'a [Step],
    reorder: bool,
}

/// A planned list write: the edited files and the entries' sites it edits.
struct ListPlan {
    files: BTreeMap<PathBuf, FileEdit>,
    sites: BTreeMap<usize, Option<Site>>,
}

/// `hyperwm.remove(<list>, <identity>)` (or HyperDE's) for an entry with an identity.
fn remove_code(list: &dyn EditableList, entry: &EntrySource) -> Option<String> {
    let identity = entry
        .identity
        .as_ref()
        .filter(|identity| !identity.is_empty())?;
    let table = Literal::Table(
        identity
            .iter()
            .map(|(name, value)| (name.clone(), Literal::Str(value.clone())))
            .collect(),
    );
    let style = Style {
        inline_tables: true,
        ..Style::default()
    };
    Some(format!(
        "{}({}, {})",
        list.remove_function(),
        Literal::Str(list.lua_name()).render(&style),
        table.render(&style)
    ))
}

/// One file's text being edited for a list write.
struct FileEdit {
    base: FileSnapshot,
    base_text: String,
    doc: Document,
    /// The lines of the touched statements, in the current text.
    touched: Vec<RangeInclusive<u32>>,
}

impl FileEdit {
    /// Applies edits to the current text (checked) and remembers the lines of their statement.
    fn apply(&mut self, edits: &[Edit], line: Option<u32>) -> Result<(), StoreError> {
        let old = self.doc.text().to_owned();
        let new = self.doc.apply(edits).map_err(|error| {
            StoreError::Io(format!("the edit failed: {error}; nothing was saved"))
        })?;
        hypertk::luaedit::verify(&old, &new, edits).map_err(|error| {
            StoreError::Io(format!(
                "the edit failed verification ({error}); nothing was saved"
            ))
        })?;
        let lines = statement_lines(&new, edits, line);
        // Edits above earlier ones move their lines.
        let delta = i64::from(line_at(&new, new.len())) - i64::from(line_at(&old, old.len()));
        let edit_line = edits
            .iter()
            .map(|edit| line_at(&old, edit.span.start))
            .min()
            .unwrap_or(1);
        if delta != 0 {
            for touched in &mut self.touched {
                if *touched.start() > edit_line {
                    let start = (i64::from(*touched.start()) + delta).max(1) as u32;
                    let end = (i64::from(*touched.end()) + delta).max(1) as u32;
                    *touched = start..=end;
                }
            }
        }
        self.touched.push(lines);
        self.doc = Document::parse(new)
            .map_err(|error| StoreError::Io(format!("the edit does not parse: {error}")))?;
        Ok(())
    }

    /// Rewrites a literal entry's table to `wanted`: field by field when the fields are the same, else the whole
    /// table.
    fn edit_entry(
        &mut self,
        list: &dyn EditableList,
        line: u32,
        wanted: &Variant,
    ) -> Result<(), StoreError> {
        let EntryLookup::Literal(site) = self.doc.find_entry(line, &list.function()) else {
            return Err(StoreError::Conflict(self.base.path.display().to_string()));
        };
        let fields = entry_fields(wanted);
        let mut edits = Vec::new();
        let mut field_by_field = true;
        for (name, value) in &fields {
            match self.doc.find_entry_field(&site, name) {
                Lookup::Literal(value_site) => match field_literal(value).map(|literal| {
                    // An integral decimal written as an integer keeps its style.
                    match literal {
                        Literal::Float(f)
                            if value_site.kind == LiteralKind::Int
                                && f.fract() == 0.0
                                && f.abs() < 9.0e15 =>
                        {
                            Literal::Int(f as i64)
                        }
                        other => other,
                    }
                }) {
                    Some(literal) => match self.doc.replace_value(&value_site, &literal) {
                        Ok(edit) => edits.push(edit),
                        Err(_) => field_by_field = false,
                    },
                    None => field_by_field = false,
                },
                _ => field_by_field = false,
            }
        }
        let table_text = &self.doc.text()[site.table.start..site.table.end];
        if field_by_field && count_fields(table_text) == Some(fields.len()) {
            // Unchanged values give edits equal to the text.
            let old = self.doc.text();
            let edits: Vec<Edit> = edits
                .into_iter()
                .filter(|edit| old.get(edit.span.start..edit.span.end) != Some(edit.text.as_str()))
                .collect();
            if edits.is_empty() {
                return Ok(());
            }
            return self.apply(&edits, Some(line));
        }
        let literal = entry_literal(wanted).ok_or_else(|| {
            StoreError::Invalid(format!(
                "an entry of {} cannot be written to {}",
                list.lua_name(),
                list.file_name()
            ))
        })?;
        let style = self.doc.style_at(site.table.start);
        let edit = Edit {
            span: site.table,
            text: literal.render(&style),
        };
        self.apply(&[edit], None)
    }

    /// Removes a literal entry's statement.
    fn remove_entry(&mut self, list: &dyn EditableList, line: u32) -> Result<(), StoreError> {
        let EntryLookup::Literal(site) = self.doc.find_entry(line, &list.function()) else {
            return Err(StoreError::Conflict(self.base.path.display().to_string()));
        };
        let edit = self
            .doc
            .remove_statement(site.stmt)
            .map_err(|error| StoreError::Io(format!("the edit failed: {error}")))?;
        self.apply(&[edit], None)
    }

    /// Removes the top-level calls that drop entries of the list ([`drop_statements`]), the last first.
    fn remove_drops(&mut self, list: &dyn EditableList) -> Result<(), StoreError> {
        while let Some(&stmt) = drop_statements(&self.doc, list).last() {
            let edit = self
                .doc
                .remove_statement(stmt)
                .map_err(|error| StoreError::Io(format!("the edit failed: {error}")))?;
            self.apply(&[edit], None)?;
        }
        Ok(())
    }

    /// Appends statements after the last call of the list's function (else at the end), and after any later call that
    /// drops earlier entries of the list (`remove`, `reset_list`): an entry added before such a call would be dropped
    /// by it at once (spec 2.6).
    fn append(&mut self, list: &dyn EditableList, code: &str) -> Result<(), StoreError> {
        let edit = self
            .doc
            .append_statement(code, append_placement(&self.doc, list))
            .map_err(|error| StoreError::Io(format!("the edit failed: {error}")))?;
        self.apply(&[edit], None)
    }

    /// Every touched line range merged into one.
    fn lines(&self) -> RangeInclusive<u32> {
        let start = self.touched.iter().map(|r| *r.start()).min().unwrap_or(1);
        let end = self.touched.iter().map(|r| *r.end()).max().unwrap_or(start);
        start..=end
    }
}

/// The length of a long bracket's opening (`[[`, `[==[`) at `at`, and its level.
fn long_bracket(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    if bytes.get(at) != Some(&b'[') {
        return None;
    }
    let level = bytes[at + 1..].iter().take_while(|b| **b == b'=').count();
    (bytes.get(at + 1 + level) == Some(&b'[')).then_some((level + 2, level))
}

/// The offset after the long bracket of `level` that closes a long string or comment whose content starts at `from`.
fn long_bracket_end(bytes: &[u8], from: usize, level: usize) -> Option<usize> {
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b']' {
            let equals = bytes[i + 1..].iter().take_while(|b| **b == b'=').count();
            if equals == level && bytes.get(i + 1 + level) == Some(&b']') {
                return Some(i + level + 2);
            }
        }
        i += 1;
    }
    None
}

/// The number of top-level fields of a table constructor's text (`None` when it is not one). Strings, long strings
/// and comments are skipped as Lua's lexer does, so that a bracket or separator inside them does not count.
fn count_fields(text: &str) -> Option<usize> {
    let inner = text.trim().strip_prefix('{')?.strip_suffix('}')?;
    let bytes = inner.as_bytes();
    let mut depth = 0i32;
    let mut count = 0usize;
    let mut has_content = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'-' && bytes.get(i + 1) == Some(&b'-') {
            i += 2;
            match long_bracket(bytes, i) {
                Some((open, level)) => i = long_bracket_end(bytes, i + open, level)?,
                None => {
                    while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                        i += 1;
                    }
                }
            }
            continue;
        }
        if let Some((open, level)) = long_bracket(bytes, i) {
            i = long_bracket_end(bytes, i + open, level)?;
            has_content = true;
            continue;
        }
        match c {
            b'"' | b'\'' => {
                i += 1;
                while i < bytes.len() && bytes[i] != c {
                    // An escape takes the next byte with it (`\"`, `\\`, an escaped line break).
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                has_content = true;
            }
            b'{' | b'(' | b'[' => {
                depth += 1;
                has_content = true;
            }
            b'}' | b')' | b']' => depth -= 1,
            b',' | b';' if depth == 0 => {
                if has_content {
                    count += 1;
                }
                has_content = false;
            }
            c if !c.is_ascii_whitespace() => has_content = true,
            _ => {}
        }
        i += 1;
    }
    if has_content {
        count += 1;
    }
    Some(count)
}

/// The 1-based line of a byte offset (Lua's line breaks: `\n`, `\r`, `\r\n`, `\n\r`).
fn line_at(text: &str, offset: usize) -> u32 {
    let bytes = text.as_bytes();
    let mut line = 1u32;
    let mut i = 0;
    while i < offset.min(bytes.len()) {
        match bytes[i] {
            b'\n' | b'\r' => {
                if i + 1 < bytes.len()
                    && (bytes[i + 1] == b'\n' || bytes[i + 1] == b'\r')
                    && bytes[i + 1] != bytes[i]
                {
                    i += 1;
                }
                line += 1;
            }
            _ => {}
        }
        i += 1;
    }
    line
}

/// The lines of the statements of `new` that hold the edits (the call's line HyperWM names errors with, through the
/// statement's last line).
fn statement_lines(new: &str, edits: &[Edit], line: Option<u32>) -> RangeInclusive<u32> {
    let Ok(doc) = Document::parse(new.to_owned()) else {
        let line = line.unwrap_or(1);
        return line..=line;
    };
    // Each edit's start in the new text: earlier edits shift it.
    let mut sorted: Vec<&Edit> = edits.iter().collect();
    sorted.sort_by_key(|edit| edit.span.start);
    let mut shift: i64 = 0;
    let mut starts = Vec::new();
    for edit in sorted {
        let start = (edit.span.start as i64 + shift).max(0) as usize;
        starts.push((start, start + edit.text.len()));
        shift += edit.text.len() as i64 - (edit.span.end - edit.span.start) as i64;
    }
    let mut first = u32::MAX;
    let mut last = 0u32;
    for (start, end) in starts {
        let containing = doc
            .statements()
            .iter()
            .find(|statement| statement.span.start <= start && end <= statement.span.end.max(start))
            .or_else(|| {
                doc.statements()
                    .iter()
                    .find(|statement| statement.span.start >= start)
            });
        match containing {
            Some(statement) => {
                first = first.min(statement.first_line);
                last = last.max(doc.line_of(statement.span.end.saturating_sub(1)));
            }
            None => {
                let at = doc.line_of(start.min(new.len()));
                first = first.min(at);
                last = last.max(at);
            }
        }
    }
    if let Some(line) = line {
        first = first.min(line);
        last = last.max(line);
    }
    if first == u32::MAX {
        first = 1;
        last = 1;
    }
    first..=last.max(first)
}

/// An `a{sv}` entry with its fields sorted by name (so that the field order does not count).
pub fn normalized(entry: &Variant) -> Variant {
    let mut fields = entry_fields(entry);
    fields.sort_by(|a, b| a.0.cmp(&b.0));
    Variant::Array(
        hypertk::dconf::VariantType::new("{sv}").expect("{sv} is a type"),
        fields
            .into_iter()
            .map(|(name, value)| {
                Variant::DictEntry(
                    Box::new(Variant::String(name)),
                    Box::new(Variant::Variant(Box::new(value))),
                )
            })
            .collect(),
    )
}

/// One step from the entries now to the wanted ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The entry at this position now becomes the wanted one at that position.
    Edit(usize, usize),
    /// The entry at this position goes.
    Remove(usize),
    /// The wanted entry at this position is new.
    Add(usize),
}

/// The steps of a reorder: when `wanted` holds the same entries as `now` in another order, every position whose entry
/// changes gets the wanted entry's content in place (the statements keep their places, so the order follows). `None`
/// when it is not a reorder.
fn reordered(now: &[Variant], wanted: &[Variant]) -> Option<Vec<Step>> {
    if now.len() != wanted.len() || now == wanted {
        return None;
    }
    let mut unmatched: Vec<&Variant> = now.iter().collect();
    for entry in wanted {
        let index = unmatched.iter().position(|known| *known == entry)?;
        unmatched.swap_remove(index);
    }
    Some(
        (0..now.len())
            .filter(|&k| now[k] != wanted[k])
            .map(|k| Step::Edit(k, k))
            .collect(),
    )
}

/// The steps from `now` to `wanted`: the longest common subsequence stays; between two kept entries, entries that go
/// and entries that come pair up as edits in order, the rest are removals or additions.
fn diff(now: &[Variant], wanted: &[Variant]) -> Vec<Step> {
    let (n, m) = (now.len(), wanted.len());
    let mut table = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i][j] = if now[i] == wanted[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let mut steps = Vec::new();
    let (mut i, mut j) = (0, 0);
    let mut gone: Vec<usize> = Vec::new();
    let mut come: Vec<usize> = Vec::new();
    let flush = |gone: &mut Vec<usize>, come: &mut Vec<usize>, steps: &mut Vec<Step>| {
        let pairs = gone.len().min(come.len());
        for k in 0..pairs {
            steps.push(Step::Edit(gone[k], come[k]));
        }
        steps.extend(gone[pairs..].iter().map(|&k| Step::Remove(k)));
        steps.extend(come[pairs..].iter().map(|&k| Step::Add(k)));
        gone.clear();
        come.clear();
    };
    while i < n || j < m {
        if i < n && j < m && now[i] == wanted[j] {
            flush(&mut gone, &mut come, &mut steps);
            i += 1;
            j += 1;
        } else if j < m && (i == n || table[i][j + 1] >= table[i + 1][j]) {
            come.push(j);
            j += 1;
        } else {
            gone.push(i);
            i += 1;
        }
    }
    flush(&mut gone, &mut come, &mut steps);
    steps
}

/// The steps from `now` to `wanted` for a list whose entries are named by `fields`: an entry whose identity is wanted
/// again is kept or edited, the others go, and wanted entries of a new identity come. Entries without the identity
/// fields never pair.
fn diff_by_identity(now: &[Variant], wanted: &[Variant], fields: &[&str]) -> Vec<Step> {
    let identity = |entry: &Variant| -> Option<Vec<Variant>> {
        let values = entry_fields(entry);
        fields
            .iter()
            .map(|field| {
                values
                    .iter()
                    .find(|(name, _)| name == field)
                    .map(|(_, value)| value.clone())
            })
            .collect()
    };
    let wanted_ids: Vec<Option<Vec<Variant>>> = wanted.iter().map(identity).collect();
    let mut paired = vec![false; wanted.len()];
    let mut steps = Vec::new();
    for (old, entry) in now.iter().enumerate() {
        let id = identity(entry);
        let partner = id.as_ref().and_then(|id| {
            (0..wanted.len()).find(|&new| !paired[new] && wanted_ids[new].as_ref() == Some(id))
        });
        match partner {
            Some(new) => {
                paired[new] = true;
                if *entry != wanted[new] {
                    steps.push(Step::Edit(old, new));
                }
            }
            None => steps.push(Step::Remove(old)),
        }
    }
    steps.extend((0..wanted.len()).filter(|&new| !paired[new]).map(Step::Add));
    steps
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;

    use super::*;

    /// A test's hook on the file about to be written.
    type Hook = Box<dyn Fn(&Path)>;

    thread_local! {
        /// A test's hook, called with the file right before a write (an editor's change at that moment).
        static BEFORE_WRITE: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    /// Runs the test hook (the writes call it).
    pub(super) fn before_write(path: &Path) {
        BEFORE_WRITE.with(|hook| {
            if let Some(hook) = hook.borrow().as_ref() {
                hook(path);
            }
        });
    }

    /// Sets the hook for the rest of the test (cleared at the end of the thread's test).
    pub(crate) fn set_before_write(hook: Option<Hook>) {
        BEFORE_WRITE.with(|cell| *cell.borrow_mut() = hook);
    }

    fn entry(name: &str, enabled: bool) -> Variant {
        normalized(&Variant::Array(
            hypertk::dconf::VariantType::new("{sv}").unwrap(),
            vec![
                Variant::DictEntry(
                    Box::new(Variant::String("name".into())),
                    Box::new(Variant::Variant(Box::new(Variant::String(name.into())))),
                ),
                Variant::DictEntry(
                    Box::new(Variant::String("enabled".into())),
                    Box::new(Variant::Variant(Box::new(Variant::Boolean(enabled)))),
                ),
            ],
        ))
    }

    /// New entries go after the last call of the list's function, or after a later `remove`, `reset_list` (or, for
    /// binds, `unbind`) that would drop them.
    #[test]
    fn new_entries_go_after_the_calls_that_would_drop_them() {
        let binds = crate::data::hyperwm::list("lists.binds").expect("the binds list");
        let after = |text: &str| -> Option<String> {
            let doc = Document::parse(text.to_owned()).expect("parses");
            match append_placement(&doc, &binds) {
                Placement::AfterLastCallOf(callee) => Some(callee),
                Placement::End => None,
            }
        };
        assert_eq!(after("hyperwm.config{ general = { gaps_in = 2 } }\n"), None);
        assert_eq!(
            after("hyperwm.remove(\"binds\", { keys = \"SUPER + Q\" })\n"),
            None
        );
        assert_eq!(
            after(
                "hyperwm.remove(\"binds\", { keys = \"SUPER + Q\" })\nhyperwm.bind{ keys = \"SUPER + W\", dispatcher = \"exec\" }\n"
            )
            .as_deref(),
            Some("hyperwm.bind")
        );
        assert_eq!(
            after(
                "hyperwm.bind{ keys = \"SUPER + W\", dispatcher = \"exec\" }\nhyperwm.remove(\"binds\", { keys = \"SUPER + Q\" })\n"
            )
            .as_deref(),
            Some("hyperwm.remove")
        );
        assert_eq!(
            after(
                "hyperwm.bind{ keys = \"SUPER + W\", dispatcher = \"exec\" }\nhyperwm.unbind(\"SUPER + Q\")\nhyperwm.reset_list(\"binds\")\n"
            )
            .as_deref(),
            Some("hyperwm.reset_list")
        );
        assert_eq!(
            after("hyperwm.bind{ keys = \"SUPER + W\", dispatcher = \"exec\" }\nhyperwm.unbind(\"SUPER + Q\")\n")
                .as_deref(),
            Some("hyperwm.unbind")
        );
        let services = crate::data::hyperde::ServicesList;
        assert_eq!(
            services.removing_functions(),
            ["hyperde.remove", "hyperde.reset_list"]
        );
    }

    /// The calls a list reset removes: `remove` and `reset_list` naming the list (Lua name, dashed alias, singular),
    /// and `unbind` for binds; never another list's, never one inside a block.
    #[test]
    fn a_list_reset_finds_the_calls_that_drop_its_entries() {
        let text = "hyperwm.remove(\"window-rules\", { name = \"a\" })\n\
                    hyperwm.remove(\"devices\", { name = \"b\" })\n\
                    hyperwm.reset_list('window_rules')\n\
                    if true then hyperwm.remove(\"window_rules\", { name = \"c\" }) end\n\
                    hyperwm.unbind(\"SUPER + Q\")\n\
                    hyperwm.remove(\"window_rule\", { name = \"d\" })\n";
        let doc = Document::parse(text.to_owned()).expect("parses");
        let lines = |list: &str| -> Vec<u32> {
            let list = crate::data::hyperwm::list(list).expect("a list");
            drop_statements(&doc, &list)
                .into_iter()
                .filter_map(|id| doc.statements().iter().find(|s| s.id == id))
                .map(|statement| statement.first_line)
                .collect()
        };
        assert_eq!(lines("lists.window_rules"), [1, 3, 6]);
        assert_eq!(lines("lists.devices"), [2]);
        assert_eq!(lines("lists.binds"), [5]);
    }

    #[test]
    fn entries_with_an_identity_pair_by_it() {
        let now = [entry("a", true), entry("b", true), entry("c", true)];
        let wanted = [entry("c", false), entry("d", true), entry("a", true)];
        assert_eq!(
            diff_by_identity(&now, &wanted, &["name"]),
            [Step::Remove(1), Step::Edit(2, 0), Step::Add(1)]
        );
    }

    #[test]
    fn the_diff_keeps_common_entries_and_pairs_the_rest() {
        let (a, b, c) = (entry("a", true), entry("b", true), entry("c", true));
        let b2 = entry("b", false);
        assert_eq!(
            diff(&[a.clone(), b.clone()], &[a.clone(), b.clone()]),
            vec![]
        );
        assert_eq!(
            diff(&[a.clone(), b.clone()], &[a.clone(), b2.clone()]),
            vec![Step::Edit(1, 1)]
        );
        assert_eq!(
            diff(&[a.clone(), b.clone()], &[a.clone(), b.clone(), c.clone()]),
            vec![Step::Add(2)]
        );
        assert_eq!(
            diff(&[a.clone(), b.clone(), c.clone()], &[a.clone(), c.clone()]),
            vec![Step::Remove(1)]
        );
    }

    #[test]
    fn a_reorder_moves_contents_in_place() {
        let (a, b, c) = (entry("a", true), entry("b", true), entry("c", true));
        assert_eq!(
            reordered(
                &[a.clone(), b.clone(), c.clone()],
                &[b.clone(), a.clone(), c.clone()]
            ),
            Some(vec![Step::Edit(0, 0), Step::Edit(1, 1)])
        );
        // Not a reorder: another entry, a different length, or no change at all.
        assert_eq!(
            reordered(&[a.clone(), b.clone()], &[b.clone(), c.clone()]),
            None
        );
        assert_eq!(
            reordered(&[a.clone(), b.clone()], std::slice::from_ref(&b)),
            None
        );
        assert_eq!(
            reordered(&[a.clone(), b.clone()], &[a.clone(), b.clone()]),
            None
        );
        // Duplicates count as often as they occur.
        assert_eq!(
            reordered(
                &[a.clone(), a.clone(), b.clone()],
                &[a.clone(), b.clone(), b.clone()]
            ),
            None
        );
    }

    #[test]
    fn written_statements_name_their_error_lines() {
        let written = Written {
            file: PathBuf::from("/cfg/hyperwm.lua"),
            lines: 3..=5,
        };
        assert!(written.names("/cfg/hyperwm.lua:4: error setting 'general.gaps_in': bad"));
        assert!(!written.names("/cfg/hyperwm.lua:7: error"));
        assert!(!written.names("/cfg/hyperwm.lua.d/x.lua:4: error"));
        assert!(!written.names("no place"));
    }

    #[test]
    fn table_fields_are_counted() {
        assert_eq!(
            count_fields("{ a = 1, b = { 1, 2 }, c = \"x,y\" }"),
            Some(3)
        );
        assert_eq!(count_fields("{}"), Some(0));
        assert_eq!(count_fields("{ a = 1, }"), Some(1));
        // Brackets, quotes and separators in comments and long strings do not count.
        assert_eq!(
            count_fields("{ a = 1, -- don't (\n b = 2, c = 3 }"),
            Some(3)
        );
        assert_eq!(
            count_fields("{ a = 1, --[[ ( , ]] b = [==[ ], ]==], c = 'it\\'s' }"),
            Some(3)
        );
        assert_eq!(count_fields("{ a = \"\\\"(\", b = 2 }"), Some(2));
        assert_eq!(count_fields("{ a = [[ unterminated }"), None);
        assert_eq!(count_fields("not a table"), None);
    }

    #[test]
    fn colours_and_integral_decimals_keep_a_numbers_style() {
        let colour =
            crate::data::hyperwm::option("decoration.blur.acrylic.tint").expect("a colour");
        assert_eq!(
            site_literal(colour, &Variant::Int64(0xff33_ccff), LiteralKind::Int),
            Some(Literal::Int(0xff33_ccff))
        );
        assert_eq!(
            site_literal(colour, &Variant::Int64(0xff33_ccff), LiteralKind::Str),
            Some(Literal::Str("0xff33ccff".into()))
        );
    }
}
