// Ported from hyper-shell (Apache-2.0):
//   Core/js/folderNames.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: `MAIN_CATEGORIES` is a slice of pairs in the JS object's key order; the suggestion keys are `&'static str`.

use std::collections::HashMap;

// The name a new folder is given, suggested from its apps, as Launcher3's FolderNameProvider suggests names from the
// apps' categories and sets a primary one (AOSP android17-qpr2-release, src/com/android/launcher3/folder/
// FolderNameProvider.java; Android takes the store's categories, here the desktop entries' main categories of the
// freedesktop menu specification). A folder without a suggestion stays untitled, shown with the hint "Edit Name".

// The main categories (Desktop Menu Specification, "Main Categories") and the suggestion each gives, in the order ties
// go by. Core/HomeItems.qml turns a key into its translated text.
pub const MAIN_CATEGORIES: [(&str, &str); 13] = [
    ("AudioVideo", "media"),
    ("Audio", "media"),
    ("Video", "media"),
    ("Development", "development"),
    ("Education", "education"),
    ("Game", "games"),
    ("Graphics", "graphics"),
    ("Network", "internet"),
    ("Office", "office"),
    ("Science", "science"),
    ("Settings", "settings"),
    ("System", "system"),
    ("Utility", "tools"),
];

fn key_of(category: &str) -> Option<&'static str> {
    MAIN_CATEGORIES
        .iter()
        .find(|(name, _)| *name == category)
        .map(|(_, key)| *key)
}

// The keys in tie order.
pub fn keys() -> Vec<&'static str> {
    let mut order: Vec<&'static str> = Vec::new();
    for (_, key) in MAIN_CATEGORIES {
        if !order.contains(&key) {
            order.push(key);
        }
    }
    order
}

// categoriesPerApp: string[][], the categories of each app of the folder. Each app counts once per key (Audio and Video
// both give media). The key shared by the most apps wins when at least two apps and at least half of them have it; ties
// go by MAIN_CATEGORIES' order. "" when none does.
pub fn suggest<C, S>(categories_per_app: &[C]) -> &'static str
where
    C: AsRef<[S]>,
    S: AsRef<str>,
{
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    for categories in categories_per_app {
        let mut seen: Vec<&'static str> = Vec::new();
        for category in categories.as_ref() {
            if let Some(key) = key_of(category.as_ref())
                && !seen.contains(&key)
            {
                seen.push(key);
                *counts.entry(key).or_insert(0) += 1;
            }
        }
    }
    let mut best = "";
    let mut best_count = 0;
    for key in keys() {
        let count = counts.get(key).copied().unwrap_or(0);
        if count > best_count {
            best = key;
            best_count = count;
        }
    }
    if best_count >= 2 && best_count * 2 >= categories_per_app.len() {
        best
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super as folder_names;

    type Apps = Vec<Vec<&'static str>>;

    #[test]
    fn shared_category_wins() {
        assert_eq!(
            folder_names::suggest(&[vec!["Network", "WebBrowser"], vec!["Network", "Email"]]),
            "internet"
        );
        assert_eq!(
            folder_names::suggest(&[
                vec!["AudioVideo", "Audio"],
                vec!["AudioVideo", "Video", "Player"]
            ]),
            "media",
            "Audio and Video count once per app"
        );
    }

    #[test]
    fn at_least_half_of_the_apps() {
        assert_eq!(
            folder_names::suggest(&[vec!["Game"], vec!["Game"], vec!["Office"], vec!["Graphics"]]),
            "games",
            "two of four is half"
        );
        assert_eq!(
            folder_names::suggest(&[
                vec!["Game"],
                vec!["Game"],
                vec!["Office"],
                vec!["Graphics"],
                vec!["Science"]
            ]),
            "",
            "two of five is not"
        );
    }

    #[test]
    fn two_apps_at_least() {
        assert_eq!(
            folder_names::suggest(&[vec!["Game"]]),
            "",
            "one app suggests nothing"
        );
        assert_eq!(
            folder_names::suggest(&[vec!["Game"], vec![]]),
            "",
            "one of two is half but a single app"
        );
    }

    #[test]
    fn ties_go_by_order() {
        assert_eq!(
            folder_names::suggest(&[vec!["Development", "Office"], vec!["Office", "Development"]]),
            "development"
        );
        assert_eq!(
            folder_names::suggest(&[vec!["System", "Utility"], vec!["Utility", "System"]]),
            "system"
        );
    }

    #[test]
    fn no_categories() {
        assert_eq!(folder_names::suggest::<Vec<&str>, &str>(&[]), "");
        assert_eq!(
            folder_names::suggest(&[vec!["X-Custom"], vec!["Qt", "KDE"]]),
            ""
        );
        let none: Apps = Vec::new();
        assert_eq!(folder_names::suggest(&none), "");
    }

    #[test]
    fn keys_are_unique() {
        let keys = folder_names::keys();
        let unique: std::collections::HashSet<&str> = keys.iter().copied().collect();
        assert_eq!(keys.len(), unique.len());
        assert_eq!(keys[0], "media");
        assert_eq!(keys[keys.len() - 1], "tools");
    }
}
