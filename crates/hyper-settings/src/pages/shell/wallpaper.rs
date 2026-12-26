// hyper-shell, no QML counterpart: the page "Wallpaper and style" (the wallpaper, its video, the colours and dark theme; docs/SETTINGS.md section 4.6).
//
// Owner: settings-pages-shell.

use super::common::{HdrKeys, hdr_rows};
use super::widgets;
use crate::controls::ControlKind;
use crate::page::{Condition, PageGroup, PageSpec, RowSpec, SectionSpec};
use crate::schema::{ColorEncoding, KeyRef};

/// The page's id.
pub const ID: &str = "shell/wallpaper";

/// The wallpaper image's key.
const WALLPAPER: &str = "/org/hyperde/shell/wallpaper";
/// The key that turns the video wallpaper on.
const VIDEO_ENABLED: KeyRef = KeyRef::new("/org/hyperde/shell/wallpaper-video/enabled");

/// The page.
pub fn page() -> PageSpec {
    let video_on = Condition::True(VIDEO_ENABLED);
    let mut video = vec![
        RowSpec::new("/org/hyperde/shell/wallpaper-video/enabled", "Play a video")
            .summary("The wallpaper plays a video instead of a still image."),
        RowSpec::new("/org/hyperde/shell/wallpaper-video/video", "Video file")
            .summary(
                "The absolute path of the video; the wallpaper shows a notice while there is none.",
            )
            .control(ControlKind::Text {
                placeholder: "Absolute path of a video".to_owned(),
            })
            .enabled_when(video_on.clone()),
        RowSpec::new("/org/hyperde/shell/wallpaper-video/outputs", "Displays")
            .summary(
                "The displays that play the video, by output name; none listed means all of them.",
            )
            .enabled_when(video_on.clone()),
    ];
    video.extend(hdr_rows(
        &HdrKeys {
            mode: "/org/hyperde/shell/wallpaper-video/hdr-mode",
            peak_nits: "/org/hyperde/shell/wallpaper-video/hdr-peak-nits",
            tone_mapping: "/org/hyperde/shell/wallpaper-video/tone-mapping",
            peak_detection: "/org/hyperde/shell/wallpaper-video/peak-detection",
        },
        Some(&video_on),
    ));
    PageSpec {
        id: ID,
        group: PageGroup::Shell,
        title: "Wallpaper and style",
        summary: "Image, video, colours, dark theme",
        icon: "wallpaper",
        keywords: &[
            "background",
            "theme",
            "material you",
            "appearance",
            "color",
            "colour",
        ],
        sections: vec![
            SectionSpec::new(
                "Wallpaper",
                vec![
                    RowSpec::custom(
                        "shell/wallpaper/image",
                        "Wallpaper image",
                        &[WALLPAPER],
                        widgets::wallpaper::build,
                    )
                    .summary(
                        "The picture behind your windows. The shell takes its colours from it.",
                    )
                    .keywords(&["picture", "background"]),
                    RowSpec::new("/org/hyperde/shell/draw-wallpaper", "Draw the wallpaper")
                        .summary("Turn this off when another program draws the wallpaper."),
                ],
            ),
            SectionSpec::new(
                "Colours",
                vec![
                    RowSpec::new("/org/hyperde/shell/dark-mode", "Dark theme")
                        .summary("Dark colours for the shell and its apps.")
                        .keywords(&["night", "light", "mode"]),
                    RowSpec::new("/org/hyperde/shell/seed-color", "Seed colour")
                        .summary(
                            "The colour the scheme grows from while there is no wallpaper image.",
                        )
                        .control(ControlKind::Color {
                            encoding: ColorEncoding::Hex,
                            allow_unset: false,
                        })
                        .enabled_when(Condition::Equals(KeyRef::new(WALLPAPER), ""))
                        .keywords(&["accent", "palette"]),
                    RowSpec::new("/org/hyperde/shell/color-scheme", "Colour scheme")
                        .summary("How the colours of the palette are made from the seed.")
                        .labels(&[
                            ("scheme-monochrome", "Monochrome"),
                            ("scheme-neutral", "Neutral"),
                            ("scheme-tonal-spot", "Tonal spot"),
                            ("scheme-vibrant", "Vibrant"),
                            ("scheme-expressive", "Expressive"),
                            ("scheme-fidelity", "Fidelity"),
                            ("scheme-content", "Content"),
                            ("scheme-rainbow", "Rainbow"),
                            ("scheme-fruit-salad", "Fruit salad"),
                        ]),
                ],
            ),
            // The colours come before the video's seven rows: they are what most people look for here.
            SectionSpec::new("Video wallpaper", video),
        ],
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::rc::Rc;

    use hypertk::dconf::Variant;

    use super::*;
    use crate::controls::Control;
    use crate::overlay::OverlayKind;
    use crate::pages::shell::widgets::testing::{
        build_row, get, mount, part, printed, row_control, set, tap,
    };
    use crate::pages::shell::widgets::wallpaper::{WallpaperControl, images_in, pictures_dir};
    use crate::testing;

    const WALLPAPER_KEY: &str = "/org/hyperde/shell/wallpaper";

    /// The row `id` of the page, mounted `width` wide on a fresh window and store.
    fn mounted(
        id: &str,
        width: Option<f32>,
    ) -> (
        hypertk::testing::HeadlessWindow,
        Rc<crate::page::PageContext>,
        Rc<dyn Control>,
    ) {
        let (window, context) = testing::context(700.0, 600.0);
        let control = row_control(&context, &page(), id);
        mount(&window, &control, width);
        (window, context, control)
    }

    #[test]
    fn the_dark_theme_switch_writes_and_follows_external_changes() {
        let (window, context, control) = mounted("/org/hyperde/shell/dark-mode", None);
        // The schema's default is dark.
        assert_eq!(printed(&context, "/org/hyperde/shell/dark-mode"), "true");
        assert_eq!(control.value_text().get(), "On");
        tap(&window, control.item());
        assert_eq!(printed(&context, "/org/hyperde/shell/dark-mode"), "false");
        assert_eq!(control.value_text().get(), "Off");
        set(
            &context,
            "/org/hyperde/shell/dark-mode",
            Variant::Boolean(true),
        );
        assert_eq!(control.value_text().get(), "On");
    }

    #[test]
    fn the_seed_colour_is_enabled_only_without_a_wallpaper_image() {
        let (window, context, control) = mounted("/org/hyperde/shell/seed-color", None);
        assert!(control.item().effective_enabled());
        set(
            &context,
            WALLPAPER_KEY,
            Variant::String("/pictures/a.png".to_owned()),
        );
        window.frame(crate::pages::shell::widgets::testing::now());
        assert!(!control.item().effective_enabled());
        set(&context, WALLPAPER_KEY, Variant::String(String::new()));
        assert!(control.item().effective_enabled());
    }

    #[test]
    fn the_video_rows_wait_for_the_video_switch() {
        let enabled = "/org/hyperde/shell/wallpaper-video/enabled";
        let (window, context, switch) = mounted(enabled, None);
        let page = page();
        let video = row_control(&context, &page, "/org/hyperde/shell/wallpaper-video/video");
        let tone = row_control(
            &context,
            &page,
            "/org/hyperde/shell/wallpaper-video/tone-mapping",
        );
        mount(&window, &video, Some(400.0));
        mount(&window, &tone, None);
        assert!(switch.item().effective_enabled());
        assert!(!video.item().effective_enabled());
        assert!(!tone.item().effective_enabled());
        tap(&window, switch.item());
        assert_eq!(printed(&context, enabled), "true");
        assert!(video.item().effective_enabled());
        assert!(tone.item().effective_enabled());
    }

    #[test]
    fn the_tone_mapping_choice_shows_the_curves_labels() {
        let (_window, context, control) =
            mounted("/org/hyperde/shell/wallpaper-video/tone-mapping", None);
        assert_eq!(control.value_text().get(), "Automatic");
        set(
            &context,
            "/org/hyperde/shell/wallpaper-video/tone-mapping",
            Variant::String("bt.2446a".to_owned()),
        );
        assert_eq!(control.value_text().get(), "BT.2446a");
        set(
            &context,
            "/org/hyperde/shell/wallpaper-video/tone-mapping",
            Variant::String("mobius".to_owned()),
        );
        assert_eq!(control.value_text().get(), "Möbius");
    }

    #[test]
    fn the_peak_brightness_spin_box_steps_by_100_nits() {
        let key = "/org/hyperde/shell/wallpaper-video/hdr-peak-nits";
        let (window, context, control) = mounted(key, None);
        // The row waits for the video switch.
        set(
            &context,
            "/org/hyperde/shell/wallpaper-video/enabled",
            Variant::Boolean(true),
        );
        assert_eq!(control.value_text().get(), "1000 nits");
        tap(&window, &part(&control, "increment"));
        assert_eq!(get(&context, key), Variant::Uint32(1100));
        tap(&window, &part(&control, "decrement"));
        tap(&window, &part(&control, "decrement"));
        assert_eq!(get(&context, key), Variant::Uint32(900));
    }

    /// A directory with some files, for the chooser.
    fn pictures(name: &str) -> PathBuf {
        let dir = testing::tmp_dir(name);
        for file in ["b.jpg", "A.PNG", "notes.txt", "c.webp"] {
            std::fs::write(dir.join(file), b"x").expect("a file");
        }
        std::fs::create_dir(dir.join("folder.png")).expect("a directory");
        dir
    }

    fn wallpaper_control(
        context: &Rc<crate::page::PageContext>,
        pictures: Option<PathBuf>,
    ) -> Rc<WallpaperControl> {
        let value = context
            .store
            .value(&crate::pages::shell::widgets::testing::key(WALLPAPER_KEY))
            .expect("the key");
        WallpaperControl::new(context, "Wallpaper image", value, pictures)
    }

    #[test]
    fn the_wallpaper_row_shows_the_path_or_the_default() {
        let (_window, context) = testing::context(700.0, 600.0);
        let control = wallpaper_control(&context, None);
        assert_eq!(control.value_text().get(), "Default wallpaper");
        set(
            &context,
            WALLPAPER_KEY,
            Variant::String("/pictures/a.png".to_owned()),
        );
        assert_eq!(control.value_text().get(), "/pictures/a.png");
    }

    #[test]
    fn use_default_writes_an_empty_path_and_is_disabled_without_an_image() {
        let (window, context) = testing::context(700.0, 600.0);
        let control = wallpaper_control(&context, None);
        let dynamic: Rc<dyn Control> = control.clone();
        mount(&window, &dynamic, Some(600.0));
        let reset = part(&dynamic, "reset");
        assert!(!reset.effective_enabled());
        set(
            &context,
            WALLPAPER_KEY,
            Variant::String("/pictures/a.png".to_owned()),
        );
        assert!(reset.effective_enabled());
        tap(&window, &reset);
        assert_eq!(printed(&context, WALLPAPER_KEY), "''");
        assert_eq!(control.value_text().get(), "Default wallpaper");
    }

    #[test]
    fn choosing_an_image_from_the_list_writes_its_path() {
        let dir = pictures("wallpaper-choose");
        let (window, context) = testing::context(700.0, 700.0);
        let control = wallpaper_control(&context, Some(dir.clone()));
        let dynamic: Rc<dyn Control> = control.clone();
        mount(&window, &dynamic, Some(600.0));
        tap(&window, &part(&dynamic, "choose"));
        assert_eq!(context.overlay.kind(), OverlayKind::Dialog);
        let chooser = control.chooser().expect("the dialog opened");
        // The images by file name, ignoring case: A.PNG, b.jpg, c.webp; no text file, no directory.
        let names: Vec<String> = chooser
            .rows
            .iter()
            .map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["A.PNG", "b.jpg", "c.webp"]);
        window.frame(crate::pages::shell::widgets::testing::now());
        tap(&window, &chooser.rows[1].1);
        assert_eq!(
            chooser.input.text.get(),
            dir.join("b.jpg").to_string_lossy()
        );
        assert!(context.overlay.activate("Choose"));
        assert_eq!(context.overlay.kind(), OverlayKind::None);
        assert_eq!(
            get(&context, WALLPAPER_KEY),
            Variant::String(dir.join("b.jpg").to_string_lossy().into_owned())
        );
    }

    #[test]
    fn a_typed_path_is_written_when_it_is_an_absolute_existing_file() {
        let dir = pictures("wallpaper-typed");
        let (window, context) = testing::context(700.0, 700.0);
        let control = wallpaper_control(&context, None);
        let dynamic: Rc<dyn Control> = control.clone();
        mount(&window, &dynamic, Some(600.0));
        tap(&window, &part(&dynamic, "choose"));
        let chooser = control.chooser().unwrap();
        assert!(chooser.rows.is_empty());
        chooser
            .input
            .text
            .set(format!("  {}  ", dir.join("c.webp").display()));
        assert!(context.overlay.activate("Choose"));
        assert_eq!(
            get(&context, WALLPAPER_KEY),
            Variant::String(dir.join("c.webp").to_string_lossy().into_owned())
        );
    }

    #[test]
    fn a_wrong_path_is_explained_and_the_dialog_comes_back_with_the_text() {
        let dir = pictures("wallpaper-wrong");
        let (window, context) = testing::context(700.0, 700.0);
        let control = wallpaper_control(&context, None);
        let dynamic: Rc<dyn Control> = control.clone();
        mount(&window, &dynamic, Some(600.0));
        for (typed, sentence) in [
            ("", "Enter the path of an image, or choose Use default"),
            ("relative/a.png", "The path must be absolute"),
            (
                dir.join("missing.png").to_str().unwrap(),
                "There is no image at that path",
            ),
            (
                dir.join("folder.png").to_str().unwrap(),
                "There is no image at that path",
            ),
        ] {
            tap(&window, &part(&dynamic, "choose"));
            control.chooser().unwrap().input.text.set(typed.to_owned());
            assert!(context.overlay.activate("Choose"));
            assert_eq!(
                context.overlay.snackbar_text().as_deref(),
                Some(sentence),
                "{typed}"
            );
            assert_eq!(context.overlay.kind(), OverlayKind::Dialog, "{typed}");
            assert_eq!(control.chooser().unwrap().input.text.get(), typed);
            assert_eq!(printed(&context, WALLPAPER_KEY), "''");
            assert!(context.overlay.activate("Cancel"));
            assert_eq!(context.overlay.kind(), OverlayKind::None);
        }
    }

    #[test]
    fn the_dialog_without_a_pictures_folder_has_the_field_alone() {
        let (window, context) = testing::context(700.0, 700.0);
        let control = wallpaper_control(
            &context,
            Some(PathBuf::from("/nonexistent-pictures-folder")),
        );
        let dynamic: Rc<dyn Control> = control.clone();
        mount(&window, &dynamic, Some(600.0));
        tap(&window, &part(&dynamic, "choose"));
        assert!(control.chooser().unwrap().rows.is_empty());
        assert!(context.overlay.activate("Cancel"));
        assert_eq!(printed(&context, WALLPAPER_KEY), "''");
    }

    #[test]
    fn the_pictures_folder_comes_from_the_environment_then_user_dirs_then_home() {
        let lookup = |pairs: Vec<(&'static str, String)>| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.clone())
            }
        };
        assert_eq!(
            pictures_dir(&lookup(vec![
                ("XDG_PICTURES_DIR", "/data/pictures".to_owned()),
                ("HOME", "/srv/someone".to_owned()),
            ])),
            Some(PathBuf::from("/data/pictures"))
        );
        // A relative value is ignored.
        let home = testing::tmp_dir("wallpaper-home");
        let home_text = home.to_string_lossy().into_owned();
        assert_eq!(
            pictures_dir(&lookup(vec![
                ("XDG_PICTURES_DIR", "pictures".to_owned()),
                ("HOME", home_text.clone()),
            ])),
            Some(home.join("Pictures"))
        );
        // The xdg-user-dirs file under the config home.
        std::fs::create_dir_all(home.join(".config")).unwrap();
        std::fs::write(
            home.join(".config/user-dirs.dirs"),
            "# comment\nXDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\nXDG_PICTURES_DIR=\"$HOME/Images\"\n",
        )
        .unwrap();
        assert_eq!(
            pictures_dir(&lookup(vec![("HOME", home_text.clone())])),
            Some(home.join("Images"))
        );
        // A config home of its own.
        let config = testing::tmp_dir("wallpaper-config");
        std::fs::write(
            config.join("user-dirs.dirs"),
            "XDG_PICTURES_DIR=\"/mnt/photos\"\n",
        )
        .unwrap();
        assert_eq!(
            pictures_dir(&lookup(vec![
                ("HOME", home_text),
                ("XDG_CONFIG_HOME", config.to_string_lossy().into_owned()),
            ])),
            Some(PathBuf::from("/mnt/photos"))
        );
        assert_eq!(pictures_dir(&lookup(vec![])), None);
    }

    #[test]
    fn images_are_found_by_extension_and_sorted_by_name() {
        let dir = pictures("wallpaper-images");
        let found: Vec<String> = images_in(&dir)
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(found, ["A.PNG", "b.jpg", "c.webp"]);
        assert!(images_in(&dir.join("missing")).is_empty());
    }

    #[test]
    fn the_page_builds_its_rows_from_the_schema() {
        let (_window, context) = testing::context(700.0, 600.0);
        let page = page();
        let wallpaper = build_row(
            &context,
            page.row("shell/wallpaper/image").expect("the row"),
        );
        assert_eq!(wallpaper.value_text().get(), "Default wallpaper");
    }
}
