// hyper-shell, no QML counterpart: the tests of the shell's page set as a whole (docs/SETTINGS.md section 12.2): every
// key placed once, every row built, ids, labels and conditions against the schema; each page's own interaction tests
// are in its file.
//
// Owner: settings-pages-shell.

use std::collections::{BTreeMap, BTreeSet};

use super::widgets::testing::build_row;
use super::{ADVANCED_ONLY, ID_PREFIX, pages};
use crate::controls::ControlKind;
use crate::page::{Condition, PageSpec, RowSpec};
use crate::schema::{KeyKind, SHELL_SCHEMA};
use crate::testing;

/// The keys of the shell's model (`org.hyperde.shell` and its children) as paths.
fn shell_keys() -> BTreeSet<String> {
    testing::model()
        .schemas()
        .iter()
        .filter(|schema| schema.root == SHELL_SCHEMA)
        .flat_map(|schema| schema.keys.iter().map(|key| key.key.path().to_owned()))
        .collect()
}

fn all_rows(pages: &[PageSpec]) -> Vec<(&'static str, &RowSpec)> {
    pages
        .iter()
        .flat_map(|page| {
            page.sections
                .iter()
                .flat_map(|section| section.rows.iter())
                .map(|row| (page.id, row))
        })
        .collect()
}

fn condition_keys(condition: &Condition, out: &mut Vec<String>) {
    match condition {
        Condition::True(key)
        | Condition::False(key)
        | Condition::Equals(key, _)
        | Condition::NotEquals(key, _) => out.push(key.path().to_owned()),
        Condition::All(conditions) | Condition::Any(conditions) => {
            for condition in conditions {
                condition_keys(condition, out);
            }
        }
    }
}

#[test]
fn every_key_of_the_shell_is_placed_by_exactly_one_row_or_advanced_only() {
    let keys = shell_keys();
    let pages = pages();
    let mut placed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (page, row) in all_rows(&pages) {
        for key in row.keys() {
            placed
                .entry(key.path().to_owned())
                .or_default()
                .push(format!("{page}: {}", row.id));
        }
    }
    let mut problems = Vec::new();
    for key in &keys {
        let rows = placed.get(key).map_or(0, Vec::len);
        let advanced_only = ADVANCED_ONLY.contains(&key.as_str());
        match (rows, advanced_only) {
            (0, false) => problems.push(format!("{key} is placed by no row")),
            (1, false) | (0, true) => {}
            (_, true) => problems.push(format!("{key} is Advanced-only and has a row")),
            (_, false) => problems.push(format!("{key} is placed by {:?}", placed[key])),
        }
    }
    for key in placed.keys() {
        if !keys.contains(key) {
            problems.push(format!("a row names {key}, which is not in the model"));
        }
    }
    for key in ADVANCED_ONLY {
        if !keys.contains(*key) {
            problems.push(format!(
                "ADVANCED_ONLY lists {key}, which is not in the model"
            ));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn page_ids_follow_the_prefix_and_row_ids_are_unique() {
    let pages = pages();
    let mut ids = BTreeSet::new();
    for page in &pages {
        assert!(page.id.starts_with(ID_PREFIX), "{}", page.id);
        assert!(ids.insert(page.id.to_owned()), "{} twice", page.id);
    }
    let mut rows = BTreeSet::new();
    for (page, row) in all_rows(&pages) {
        assert!(rows.insert(row.id.clone()), "{page}: {} twice", row.id);
    }
    // The stubs' order.
    let order: Vec<&str> = pages.iter().map(|page| page.id).collect();
    assert_eq!(
        order,
        [
            "shell/wallpaper",
            "shell/display",
            "shell/home",
            "shell/dock",
            "shell/panel",
            "shell/shade",
            "shell/notifications",
            "shell/keyboards",
            "shell/lock",
            "shell/screensaver",
            "shell/idle",
        ]
    );
}

#[test]
fn every_enum_row_with_labels_labels_every_nick_and_only_nicks() {
    let model = testing::model();
    for (page, row) in all_rows(&pages()) {
        if row.labels.is_empty() {
            continue;
        }
        let key = row.key.as_ref().expect("a row with labels has a key");
        let info = model
            .key(key)
            .unwrap_or_else(|| panic!("{page}: {}", key.path()));
        let KeyKind::Enum { nicks } = &info.kind else {
            panic!("{page}: {} is not an enum", key.path());
        };
        let labelled: BTreeSet<&str> = row.labels.iter().map(|(nick, _)| *nick).collect();
        let expected: BTreeSet<&str> = nicks.iter().map(String::as_str).collect();
        assert_eq!(labelled, expected, "{page}: {}", key.path());
        assert_eq!(
            labelled.len(),
            row.labels.len(),
            "{page}: {} repeats a nick",
            key.path()
        );
    }
}

#[test]
fn every_condition_names_a_key_of_the_model() {
    let keys = shell_keys();
    for (page, row) in all_rows(&pages()) {
        for condition in row.visible_when.iter().chain(row.enabled_when.iter()) {
            let mut named = Vec::new();
            condition_keys(condition, &mut named);
            for key in named {
                assert!(keys.contains(&key), "{page}: {}: {key}", row.id);
            }
        }
    }
}

#[test]
fn every_row_has_a_title_and_a_summary_that_says_more() {
    for (page, row) in all_rows(&pages()) {
        assert!(!row.title.is_empty(), "{page}: {}", row.id);
        if let Some(summary) = row.summary {
            assert!(summary.ends_with('.'), "{page}: {}: {summary}", row.id);
            assert_ne!(
                summary.trim_end_matches('.'),
                row.title,
                "{page}: {}",
                row.id
            );
        }
    }
}

#[test]
fn the_panel_page_has_no_row_and_every_other_page_shows() {
    let model = testing::model();
    for page in pages() {
        assert_eq!(
            page.shows_in(&model),
            page.id != "shell/panel",
            "{}",
            page.id
        );
    }
}

#[test]
fn a_shell_schema_without_the_p4_and_p5_keys_still_shows_its_pages() {
    // The keys the pages place that an older schema lacks make their rows unbuilt (section 4.5), not the page:
    // `screensaver` and `lock` need children an older shell does not have, so against a model without them
    // `shows_in` is false and the others stay.
    let model = crate::schema::SchemaModel::from_xml(
        &[(
            "org.hyperde.shell.gschema.xml",
            r#"<schemalist><schema id="org.hyperde.shell" path="/org/hyperde/shell/">
                 <key name="dark-mode" type="b"><default>true</default></key>
                 <key name="do-not-disturb" type="b"><default>false</default></key>
               </schema></schemalist>"#,
        )],
        &[SHELL_SCHEMA],
    )
    .expect("a small schema compiles");
    let shown: Vec<&str> = pages()
        .into_iter()
        .filter(|page| page.shows_in(&model))
        .map(|page| page.id)
        .collect();
    assert!(shown.contains(&"shell/wallpaper"));
    assert!(shown.contains(&"shell/notifications"));
    assert!(!shown.contains(&"shell/lock"));
    assert!(!shown.contains(&"shell/screensaver"));
    assert!(!shown.contains(&"shell/idle"));
}

#[test]
fn every_row_builds_its_control_on_the_schemas() {
    let (window, context) = testing::context(800.0, 600.0);
    super::widgets::testing::now();
    for page in pages() {
        for section in &page.sections {
            for row in &section.rows {
                let control = build_row(&context, row);
                // Reading what a row view reads must not panic.
                let _ = control.value_text().get();
                let _ = control.placement();
            }
        }
    }
    window.frame(super::widgets::testing::now());
}

#[test]
fn explicit_number_controls_stay_inside_their_keys_ranges() {
    let model = testing::model();
    for (page, row) in all_rows(&pages()) {
        let Some(key) = &row.key else { continue };
        let Some(info) = model.key(key) else { continue };
        let crate::page::ControlSpec::Kind(kind) = &row.control else {
            continue;
        };
        let params = match kind {
            ControlKind::Slider(params) | ControlKind::SpinBox(params) => params,
            _ => continue,
        };
        if let KeyKind::Integer { min, max, ranged } = &info.kind
            && *ranged
        {
            assert!(
                params.min >= *min as f64 && params.max <= *max as f64,
                "{page}: {}",
                key.path()
            );
        }
        if let KeyKind::Double { min, max, ranged } = &info.kind
            && *ranged
        {
            assert!(
                params.min >= *min && params.max <= *max,
                "{page}: {}",
                key.path()
            );
        }
    }
}

// The pages drawn by a page view, as the window draws them.

mod page_views {
    use std::rc::Rc;
    use std::time::Duration;

    use hypertk::core::geom::Point;
    use hypertk::dconf::Variant;
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::super::pages;
    use super::super::widgets::set_test_outputs;
    use super::super::widgets::testing::{get, printed, set};
    use crate::page::{PageContext, PageSpec};
    use crate::page_view::PageView;
    use crate::testing;

    fn show(spec: &PageSpec) -> (HeadlessWindow, Rc<PageContext>, Rc<PageView>) {
        let (window, context) = testing::context(1000.0, 900.0);
        let view = PageView::new(&context, spec);
        window.content_item().add_child(view.item());
        view.item().anchors().fill(Some(&window.content_item()));
        window.frame(Duration::from_millis(16));
        (window, context, view)
    }

    fn page_named(id: &str) -> PageSpec {
        pages()
            .into_iter()
            .find(|page| page.id == id)
            .unwrap_or_else(|| panic!("a page {id}"))
    }

    #[test]
    fn every_page_builds_with_every_one_of_its_rows() {
        let model = testing::model();
        set_test_outputs(&["DP-1"]);
        for spec in pages() {
            let (_window, _context, view) = show(&spec);
            let built: Vec<String> = view.rows().iter().map(|row| row.geometry().id).collect();
            let expected: Vec<String> = spec
                .sections
                .iter()
                .flat_map(|section| section.rows.iter())
                .filter(|row| crate::page::row_builds(row, &model))
                .map(|row| row.id.clone())
                .collect();
            assert_eq!(built, expected, "{}", spec.id);
        }
    }

    #[test]
    fn the_custom_rows_are_as_wide_as_their_rows_and_have_a_height() {
        set_test_outputs(&["DP-1", "HDMI-A-1"]);
        for (page, row) in [
            ("shell/wallpaper", "shell/wallpaper/image"),
            ("shell/display", "shell/display/screens"),
            ("shell/keyboards", "shell/keyboards/modes"),
        ] {
            let (_window, _context, view) = show(&page_named(page));
            let geometry = view
                .rows()
                .iter()
                .map(|row| row.geometry())
                .find(|geometry| geometry.id == row)
                .unwrap_or_else(|| panic!("{row}"));
            // A row's padding is 16 dp on each side.
            assert_eq!(geometry.control.width, geometry.rect.width - 32.0, "{row}");
            assert!(
                geometry.control.height >= 90.0 || row != "shell/wallpaper/image",
                "{row}"
            );
            assert!(
                geometry.control.height >= 112.0 || row == "shell/wallpaper/image",
                "{row}: two outputs"
            );
            assert!(geometry.rect.height > geometry.control.height, "{row}");
        }
    }

    #[test]
    fn the_night_light_times_appear_with_the_custom_schedule() {
        let (_window, context, view) = show(&page_named("shell/display"));
        let shown = |id: &str| {
            view.rows()
                .into_iter()
                .find(|row| row.geometry().id == id)
                .unwrap_or_else(|| panic!("{id}"))
                .shown()
        };
        let start = shown("/org/hyperde/shell/night-light-start");
        let end = shown("/org/hyperde/shell/night-light-end");
        assert!(!start.get() && !end.get());
        set(
            &context,
            "/org/hyperde/shell/night-light-schedule",
            Variant::String("custom".to_owned()),
        );
        assert!(start.get() && end.get());
    }

    #[test]
    fn a_tap_on_the_do_not_disturb_row_writes_the_key() {
        let (window, context, view) = show(&page_named("shell/notifications"));
        let row = view.rows()[0].geometry();
        let at = Point::new(row.rect.x + 40.0, row.rect.center().y);
        window.motion(
            MotionAction::Down,
            DeviceClass::Mouse,
            at,
            Duration::from_millis(100),
        );
        window.motion(
            MotionAction::Up,
            DeviceClass::Mouse,
            at,
            Duration::from_millis(150),
        );
        assert_eq!(
            printed(&context, "/org/hyperde/shell/do-not-disturb"),
            "true"
        );
        assert_eq!(view.rows()[0].geometry().text, "On");
    }

    #[test]
    fn the_rows_are_found_by_id_and_by_the_key_of_a_custom_row() {
        let (_window, _context, view) = show(&page_named("shell/display"));
        assert!(view.reveal("shell/display/screens"));
        assert!(view.reveal("/org/hyperde/shell/displays"));
        assert!(view.reveal("/org/hyperde/shell/night-light"));
        assert!(!view.reveal("/org/hyperde/shell/dark-mode"));
    }

    #[test]
    fn a_row_follows_the_value_of_its_key_in_the_layout_report() {
        let (_window, context, view) = show(&page_named("shell/display"));
        let value = |view: &PageView| {
            view.rows()
                .iter()
                .map(|row| row.geometry())
                .find(|geometry| geometry.id == "/org/hyperde/shell/display-size")
                .and_then(|geometry| geometry.value)
        };
        assert_eq!(value(&view).as_deref(), Some("1.0"));
        set(
            &context,
            "/org/hyperde/shell/display-size",
            Variant::Double(1.5),
        );
        assert_eq!(value(&view).as_deref(), Some("1.5"));
        assert_eq!(
            get(&context, "/org/hyperde/shell/display-size"),
            Variant::Double(1.5)
        );
    }
}
