// hyper-shell, no QML counterpart.
//
// Where the Material colours come from (docs/SETTINGS.md section 5.1): the rule every program that computes the shell's
// palette applies to the dconf keys `theme-source` and `theme-wallpaper` of `org.hyperde.shell`. The shell,
// hyper-dialog and hyper-screenshot share it, so that they pick the same image (the settings window's style previews
// wear the shell's own scheme and compute nothing).

/// The `theme-source` nick of the accent colour: the colours come from `seed-color`.
pub const ACCENT: &str = "accent";

/// The image the colours come from for a `theme-source` and a `theme-wallpaper`: the image with "wallpaper" (and with
/// any nick but "accent"), '' (no image: the colours come from `seed-color`) with "accent". An empty `theme-wallpaper`
/// is no image either, so the seed colour serves it too.
pub fn image_of(theme_source: &str, theme_wallpaper: String) -> String {
    if theme_source == ACCENT {
        String::new()
    } else {
        theme_wallpaper
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wallpaper_source_takes_the_theme_image() {
        assert_eq!(image_of("wallpaper", "/a.png".to_owned()), "/a.png");
        assert_eq!(image_of("wallpaper", String::new()), "");
    }

    #[test]
    fn the_accent_source_takes_no_image() {
        assert_eq!(image_of(ACCENT, "/a.png".to_owned()), "");
        assert_eq!(image_of("accent", String::new()), "");
    }

    #[test]
    fn a_nick_nobody_knows_counts_as_the_wallpaper() {
        assert_eq!(image_of("", "/a.png".to_owned()), "/a.png");
        assert_eq!(image_of("nonsense", "/a.png".to_owned()), "/a.png");
    }
}
