// hyper-shell, no QML counterpart: the Applications pages' tests (docs/SETTINGS.md section 5.14, test codes L and
// RO): the `mimeapps.list` edits against the specification's format, the choices from desktop entries in a fixture
// tree.
//
// Owner: settings-system.

use std::fs;

use super::*;
use crate::services::{ServiceConfig, Services};
use crate::testing::tmp_dir;

fn write(path: &std::path::Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn a_missing_file_gets_the_group_and_every_type_of_the_row() {
    let text = set_default_applications(
        "",
        &["x-scheme-handler/http", "text/html"],
        "browser.desktop",
    );
    assert_eq!(
        text,
        "[Default Applications]\nx-scheme-handler/http=browser.desktop;\ntext/html=browser.desktop;\n"
    );
}

#[test]
fn existing_lines_are_replaced_and_everything_else_stays() {
    let before = "# my choices\n[Added Associations]\ntext/html=old.desktop;\n\n[Default Applications]\ntext/html=old.desktop;other.desktop;\nimage/png=viewer.desktop;\n\n[Removed Associations]\ntext/plain=gone.desktop;\n";
    let after = set_default_applications(
        before,
        &["x-scheme-handler/http", "text/html"],
        "new.desktop",
    );
    assert_eq!(
        after,
        "# my choices\n[Added Associations]\ntext/html=old.desktop;\n\n[Default Applications]\ntext/html=new.desktop;\nimage/png=viewer.desktop;\nx-scheme-handler/http=new.desktop;\n\n[Removed Associations]\ntext/plain=gone.desktop;\n"
    );
    // Writing the same choice again changes nothing.
    assert_eq!(
        set_default_applications(
            &after,
            &["x-scheme-handler/http", "text/html"],
            "new.desktop"
        ),
        after
    );
}

#[test]
fn a_file_without_the_group_keeps_its_text_and_gets_the_group_at_the_end() {
    let before = "[Added Associations]\ntext/html=a.desktop;\n";
    let after = set_default_applications(before, &["text/calendar"], "cal.desktop");
    assert_eq!(
        after,
        "[Added Associations]\ntext/html=a.desktop;\n\n[Default Applications]\ntext/calendar=cal.desktop;\n"
    );
}

#[test]
fn the_group_may_be_the_last_one_without_a_final_newline() {
    let after = set_default_applications(
        "[Default Applications]\na/b=x.desktop;",
        &["c/d"],
        "y.desktop",
    );
    assert_eq!(
        after,
        "[Default Applications]\na/b=x.desktop;\nc/d=y.desktop;\n"
    );
}

/// A fixture system: applications in a data directory, the user's configuration directory.
fn fixture(name: &str) -> (Rc<Services>, PathBuf) {
    let dir = tmp_dir(name);
    let config = ServiceConfig::headless(&dir);
    let share = config.data_dirs[0].clone();
    for (file, entry_name, mimes) in [
        (
            "alpha.desktop",
            "Alpha Browser",
            "x-scheme-handler/http;text/html;",
        ),
        (
            "beta.desktop",
            "beta viewer",
            "x-scheme-handler/http;image/png;",
        ),
        ("gamma.desktop", "Gamma Mail", "x-scheme-handler/mailto;"),
    ] {
        write(
            &share.join("applications").join(file),
            &format!(
                "[Desktop Entry]\nType=Application\nName={entry_name}\nExec=true\nMimeType={mimes}\n"
            ),
        );
    }
    let home_config = config.config_home.clone().unwrap();
    (Services::new(config, None), home_config)
}

#[test]
fn the_choices_are_the_applications_of_the_rows_first_type_by_name() {
    let (services, _) = fixture("apps-choices");
    let applications = Applications::load(&services);
    let web = &DEFAULT_ROWS[0];
    let choices = applications.choices(web);
    assert_eq!(
        choices,
        vec![
            ("alpha.desktop".to_owned(), "Alpha Browser".to_owned()),
            ("beta.desktop".to_owned(), "beta viewer".to_owned())
        ]
    );
    let mail = &DEFAULT_ROWS[1];
    assert_eq!(
        applications.choices(mail),
        vec![("gamma.desktop".to_owned(), "Gamma Mail".to_owned())]
    );
    // No application lists the calendar type.
    assert!(applications.choices(&DEFAULT_ROWS[2]).is_empty());
}

#[test]
fn writing_a_choice_changes_the_default_the_row_shows() {
    let (services, config) = fixture("apps-write");
    let applications = Applications::load(&services);
    let web = DEFAULT_ROWS[0];
    // Without a list the first association is the default.
    assert_eq!(applications.current(&web).as_deref(), Some("alpha.desktop"));
    write_default(&services, web.mime_types, "beta.desktop").expect("the list is written");
    let text = fs::read_to_string(config.join("mimeapps.list")).unwrap();
    assert_eq!(
        text,
        "[Default Applications]\nx-scheme-handler/http=beta.desktop;\nx-scheme-handler/https=beta.desktop;\ntext/html=beta.desktop;\napplication/xhtml+xml=beta.desktop;\n"
    );
    let before = applications.revision.get_untracked();
    applications.reload();
    assert_eq!(
        applications.revision.get_untracked(),
        before.wrapping_add(1)
    );
    assert_eq!(applications.current(&web).as_deref(), Some("beta.desktop"));
    assert_eq!(applications.overridden_by(&web, "beta.desktop"), None);
}

#[test]
fn a_desktop_specific_list_of_higher_precedence_is_reported_as_overriding() {
    let (services, config) = fixture("apps-override");
    // The specification puts `<desktop>-mimeapps.list` before `mimeapps.list` in the same directory.
    write(
        &config.join("fixture-mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/http=alpha.desktop;\n",
    );
    let web = DEFAULT_ROWS[0];
    write_default(&services, web.mime_types, "beta.desktop").unwrap();
    let applications = Applications::load_for(&services, vec!["Fixture".to_owned()]);
    assert_eq!(applications.current(&web).as_deref(), Some("alpha.desktop"));
    assert_eq!(
        applications.overridden_by(&web, "beta.desktop"),
        Some(config.join("fixture-mimeapps.list"))
    );
    // Without the desktop's name the file does not count and the choice stands.
    let applications = Applications::load_for(&services, Vec::new());
    assert_eq!(applications.current(&web).as_deref(), Some("beta.desktop"));
    assert_eq!(applications.overridden_by(&web, "beta.desktop"), None);
}

/// The row with an id.
fn row_of(id: &str) -> DefaultRow {
    *DEFAULT_ROWS
        .iter()
        .find(|row| row.id == id)
        .unwrap_or_else(|| panic!("{id}"))
}

#[test]
fn the_pages_have_the_contracts_rows() {
    let page = default_page();
    assert_eq!(page.id, "apps");
    assert_eq!(page.category, "apps");
    let ids: Vec<&str> = page.rows().map(|row| row.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "apps/default/web",
            "apps/default/mail",
            "apps/default/maps",
            "apps/default/calendar",
            "apps/default/files",
            "apps/default/archives",
            "apps/default/text",
            "apps/default/pdf",
            "apps/default/word-processor",
            "apps/default/spreadsheet",
            "apps/default/presentation",
            "apps/default/music",
            "apps/default/video",
            "apps/default/photos",
            "apps/default/removable-media",
            "apps/default/terminal",
            "apps/default/permissions"
        ]
    );
    // GNOME's seven kinds come first in the table, with GNOME's types first in each row.
    assert_eq!(
        DEFAULT_ROWS[0].mime_types[..3],
        [
            "x-scheme-handler/http",
            "x-scheme-handler/https",
            "text/html"
        ]
    );
    assert_eq!(DEFAULT_ROWS[1].mime_types, ["x-scheme-handler/mailto"]);
    assert_eq!(DEFAULT_ROWS[2].mime_types[0], "text/calendar");
    assert_eq!(
        DEFAULT_ROWS[3].mime_types[..3],
        ["audio/mpeg", "audio/flac", "audio/x-vorbis+ogg"]
    );
    assert_eq!(
        DEFAULT_ROWS[4].mime_types[..3],
        ["video/mp4", "video/x-matroska", "video/webm"]
    );
    assert_eq!(
        DEFAULT_ROWS[5].mime_types[..3],
        ["image/jpeg", "image/png", "image/webp"]
    );
    assert_eq!(DEFAULT_ROWS[6].mime_types[0], "inode/directory");
}

#[test]
fn the_rows_are_in_dms_cards_with_dms_kinds() {
    // DMS's DefaultAppsTab: the cards Internet, Utilities, Documents and Multimedia and their kinds.
    let page = default_page();
    let cards: Vec<(Option<&str>, Vec<&str>)> = page
        .sections
        .iter()
        .map(|section| {
            (
                section.title,
                section.rows.iter().map(|row| row.title).collect(),
            )
        })
        .collect();
    assert_eq!(
        cards,
        [
            (Some("Internet"), vec!["Web", "Mail", "Maps"]),
            (
                Some("Utilities"),
                vec!["Calendar", "Files", "Archive manager"]
            ),
            (
                Some("Documents"),
                vec![
                    "Text editor",
                    "PDF reader",
                    "Word processor",
                    "Spreadsheet",
                    "Presentation"
                ]
            ),
            (Some("Multimedia"), vec!["Music", "Video", "Photos"]),
            (
                Some("Unavailable on this system"),
                vec!["Removable media", "Terminal", "Application permissions"]
            ),
        ]
    );
    // Every kind of the table is in exactly one card of the page.
    assert_eq!(
        page.rows()
            .filter(|row| row.id.starts_with("apps/default/"))
            .count(),
        DEFAULT_ROWS.len() + UNAVAILABLE.len()
    );
    // DMS's first type of the kinds it adds decides the applications offered.
    for (id, first) in [
        ("apps/default/maps", "x-scheme-handler/geo"),
        ("apps/default/archives", "application/zip"),
        ("apps/default/text", "text/plain"),
        ("apps/default/pdf", "application/pdf"),
        (
            "apps/default/word-processor",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
        (
            "apps/default/spreadsheet",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ),
        (
            "apps/default/presentation",
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        ),
    ] {
        assert_eq!(row_of(id).mime_types[0], first, "{id}");
    }
    // The terminal is explained, not offered.
    let terminal = page.row("apps/default/terminal").unwrap();
    assert!(
        terminal
            .read_only
            .is_some_and(|reason| reason.contains("xdg-terminal-exec"))
    );
}

#[test]
fn a_new_kinds_choice_is_written_for_all_of_its_types_and_offers_its_applications() {
    let (services, config) = fixture("apps-archives");
    let share = services.config().data_dirs[0].clone();
    write(
        &share.join("applications/delta.desktop"),
        "[Desktop Entry]\nType=Application\nName=Delta Archiver\nExec=true\nMimeType=application/zip;application/gzip;\n",
    );
    let applications = Applications::load(&services);
    let archives = row_of("apps/default/archives");
    assert_eq!(
        applications.choices(&archives),
        vec![("delta.desktop".to_owned(), "Delta Archiver".to_owned())]
    );
    // The browser of the fixture is not offered for archives, nor the archiver for the web.
    assert_eq!(applications.choices(&DEFAULT_ROWS[0]).len(), 2);
    write_default(&services, archives.mime_types, "delta.desktop").unwrap();
    let text = fs::read_to_string(config.join("mimeapps.list")).unwrap();
    for mime in archives.mime_types {
        assert!(text.contains(&format!("{mime}=delta.desktop;")), "{mime}");
    }
    assert_eq!(text.lines().count(), 1 + archives.mime_types.len());
}
