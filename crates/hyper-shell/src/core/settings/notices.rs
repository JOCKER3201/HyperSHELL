// hyper-shell, no QML counterpart: the desktop notifications about the shell's own settings files (settings
// specification, sections 3.2 and 4.4). One notification per file of hyper-shell.lua that failed in a generation (a
// file that keeps its last good settings says so; a file without them is skipped; a refused file says why), and one
// when the state file was found corrupt (it is renamed and the shell's state starts from its built-ins). The log, the
// settings app's banners and its file list carry the same errors; keys with a bad value or an unknown name skip only
// that key and are not notified (section 3.2).
//
// Owner: the main session after fleet 5 (the shell-on-lua review's open item).

use std::rc::Rc;

use hypertk::settings::LuaSettings;
use hypertk_luaconf::data::Snapshot;
use hypertk_luaconf::report::ConfigError;
use hypertk_luaconf::stage::FileStatus;

/// One notification: its summary and body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub summary: String,
    pub body: String,
}

/// The summary of a failing settings file.
const FILE_SUMMARY: &str = "Error in the shell's settings";
/// The summary of a corrupt state file.
const STATE_SUMMARY: &str = "The shell's saved state was reset";

/// The notices of one generation: one per file that did not settle `Ok`, in plan order.
pub fn generation_notices(snapshot: &Snapshot) -> Vec<Notice> {
    snapshot
        .generation()
        .files
        .iter()
        .filter_map(|(_, status)| {
            let body = match status {
                FileStatus::Ok => return None,
                FileStatus::ReusedLastGood { error, .. } => {
                    format!("{error}; last good settings kept")
                }
                FileStatus::Skipped { error } => {
                    format!("{error}; the file is skipped until it is fixed")
                }
                FileStatus::Refused { error } => format!("{error}; the file is not read"),
            };
            Some(Notice {
                summary: FILE_SUMMARY.to_owned(),
                body,
            })
        })
        .collect()
}

/// The notice of a state file error (corrupt and renamed, or unreadable).
pub fn state_notice(error: &ConfigError) -> Notice {
    Notice {
        summary: STATE_SUMMARY.to_owned(),
        body: format!(
            "{error}. The shell goes on from its defaults for the state it keeps (the home screen, the dock, the \
             quick settings toggles); your settings in hyper-shell.lua are not affected."
        ),
    }
}

/// Follows `source` for as long as it lives: posts the notices of its current generation and of the state file's
/// error met at creation now, and those of every later generation and state file error as they come. `post` sends one
/// notice (the shell's own notification server, once it serves).
pub fn follow(source: &LuaSettings, post: Rc<dyn Fn(Notice)>) {
    for notice in generation_notices(&source.snapshot()) {
        post(notice);
    }
    if let Some(error) = source.state_error() {
        post(state_notice(&error));
    }
    let on_generation = post.clone();
    source
        .watch_generation(move |snapshot| {
            for notice in generation_notices(snapshot) {
                on_generation(notice);
            }
        })
        .detach();
    source
        .watch_state_errors(move |error| post(state_notice(error)))
        .detach();
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::core::settings::testing::LuaFixture;

    type Posted = Rc<RefCell<Vec<Notice>>>;

    fn recorder() -> (Posted, Rc<dyn Fn(Notice)>) {
        let posted: Posted = Rc::new(RefCell::new(Vec::new()));
        let sink = posted.clone();
        (
            posted,
            Rc::new(move |notice| sink.borrow_mut().push(notice)),
        )
    }

    #[test]
    fn a_good_generation_and_state_file_post_nothing() {
        let fixture = LuaFixture::new("notices-good");
        fixture.write("hyper-shell.lua", "hypershell.config{ dark_mode = true }\n");
        let source = fixture.source();
        let (posted, post) = recorder();
        follow(&source, post);
        assert!(posted.borrow().is_empty(), "{:?}", posted.borrow());
    }

    #[test]
    fn a_failing_file_is_notified_at_start_and_again_with_its_last_good_settings() {
        let fixture = LuaFixture::new("notices-failing");
        fixture.write(
            "hyper-shell.lua.d/20-broken.lua",
            "hypershell.config{ dark_mode = true }\nerror('boom')\n",
        );
        let source = fixture.source();
        let (posted, post) = recorder();
        follow(&source, post);
        {
            let posted = posted.borrow();
            assert_eq!(posted.len(), 1, "{posted:?}");
            assert_eq!(posted[0].summary, FILE_SUMMARY);
            assert!(
                posted[0].body.contains("20-broken.lua:2:"),
                "{}",
                posted[0].body
            );
            assert!(
                posted[0]
                    .body
                    .ends_with("the file is skipped until it is fixed"),
                "{}",
                posted[0].body
            );
        }

        // Fixed: a new generation without errors posts nothing.
        fixture.write(
            "hyper-shell.lua.d/20-broken.lua",
            "hypershell.config{ dark_mode = true }\n",
        );
        source.reload();
        assert_eq!(posted.borrow().len(), 1);

        // Broken again on a reload: the file keeps its last good settings, and the notice says so.
        fixture.write(
            "hyper-shell.lua.d/20-broken.lua",
            "hypershell.config{ dark_mode = false }\nerror('again')\n",
        );
        source.reload();
        let posted = posted.borrow();
        assert_eq!(posted.len(), 2, "{posted:?}");
        assert!(
            posted[1].body.contains("20-broken.lua:2:"),
            "{}",
            posted[1].body
        );
        assert!(
            posted[1].body.ends_with("last good settings kept"),
            "{}",
            posted[1].body
        );
    }

    #[test]
    fn a_bad_value_skips_only_its_key_and_is_not_notified() {
        let fixture = LuaFixture::new("notices-bad-value");
        fixture.write(
            "hyper-shell.lua",
            "hypershell.config{ dark_mode = 'yes', no_such_key = 1 }\n",
        );
        let source = fixture.source();
        assert!(!source.snapshot().errors().is_empty());
        let (posted, post) = recorder();
        follow(&source, post);
        assert!(posted.borrow().is_empty(), "{:?}", posted.borrow());
    }

    #[test]
    fn a_corrupt_state_file_is_notified_at_start_and_on_reload() {
        let fixture = LuaFixture::new("notices-state");
        let state = fixture.state_file();
        std::fs::create_dir_all(fixture.state_dir()).unwrap();
        std::fs::write(&state, "return { version = 1, values = { do_not_disturb = ").unwrap();
        let source = fixture.source();
        let (posted, post) = recorder();
        follow(&source, post);
        {
            let posted = posted.borrow();
            assert_eq!(posted.len(), 1, "{posted:?}");
            assert_eq!(posted[0].summary, STATE_SUMMARY);
            assert!(
                posted[0].body.contains("hyper-shell-state.lua"),
                "{}",
                posted[0].body
            );
        }

        std::fs::write(&state, "not a table at all").unwrap();
        source.reload_state();
        let posted = posted.borrow();
        assert_eq!(posted.len(), 2, "{posted:?}");
        assert_eq!(posted[1].summary, STATE_SUMMARY);
    }
}
