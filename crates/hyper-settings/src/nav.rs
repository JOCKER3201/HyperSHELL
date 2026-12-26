// hyper-shell, no QML counterpart: where the window is (docs/SETTINGS.md section 8.1): the start (navigation list),
// a page, the search; the back history; the compact or expanded layout.
//
// Owner: settings-core.

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::{Memo, Prop};

use crate::schema::KeyRef;

/// A place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    /// The navigation list (compact: the whole window; expanded: the first page is shown beside it).
    Start,
    /// A page by id; `reveal`: a row id or key path to scroll to and highlight once the page shows.
    Page { id: String, reveal: Option<String> },
    /// The search results for the text.
    Search(String),
}

/// The navigation state.
pub struct Navigation {
    /// The current place.
    pub current: Prop<Location>,
    /// The places back to go to (the current one not included).
    history: Rc<RefCell<Vec<Location>>>,
    /// The history's length (tracked: `can_go_back`, `shown_page`).
    depth: Prop<usize>,
}

impl Navigation {
    /// At the start.
    pub fn new() -> Rc<Navigation> {
        Rc::new(Navigation {
            current: Prop::new(Location::Start),
            history: Rc::new(RefCell::new(Vec::new())),
            depth: Prop::new(0),
        })
    }

    /// Goes to a place (pushing the current one; a `Search` replaces a `Search`; going to the current place does
    /// nothing).
    pub fn open(&self, location: Location) {
        let current = self.current.get_untracked();
        if current == location {
            return;
        }
        let replace = matches!(
            (&current, &location),
            (Location::Search(_), Location::Search(_))
        );
        hypertk::batch(|| {
            if !replace {
                self.history.borrow_mut().push(current);
                self.depth.set(self.history.borrow().len());
            }
            self.current.set(location);
        });
    }

    /// Opens a page, revealing a row or key.
    #[allow(
        dead_code,
        reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
    )]
    pub fn open_page(&self, id: &str, reveal: Option<&KeyRef>) {
        self.open(Location::Page {
            id: id.to_owned(),
            reveal: reveal.map(|key| key.path().to_owned()),
        });
    }

    /// Goes back one place; whether there was one.
    pub fn back(&self) -> bool {
        let previous = self.history.borrow_mut().pop();
        match previous {
            Some(location) => {
                hypertk::batch(|| {
                    self.depth.set(self.history.borrow().len());
                    self.current.set(location);
                });
                true
            }
            None => false,
        }
    }

    /// Whether back leads somewhere.
    pub fn can_go_back(&self) -> Memo<bool> {
        let depth = self.depth.clone();
        Memo::new(move || depth.get() > 0)
    }

    /// The page shown in the page pane (expanded: the current page, or the last page, or `first_page` at the start).
    pub fn shown_page(&self, first_page: &str) -> Memo<Option<String>> {
        let (current, depth, history) = (
            self.current.clone(),
            self.depth.clone(),
            self.history.clone(),
        );
        let first = first_page.to_owned();
        Memo::new(move || {
            // The history changes with its depth.
            let _ = depth.get();
            match current.get() {
                Location::Page { id, .. } => Some(id),
                Location::Start => Some(first.clone()),
                Location::Search(_) => history
                    .borrow()
                    .iter()
                    .rev()
                    .find_map(|location| match location {
                        Location::Page { id, .. } => Some(id.clone()),
                        _ => None,
                    })
                    .or_else(|| Some(first.clone())),
            }
        })
    }

    /// The history's places (tests).
    #[cfg(test)]
    pub(crate) fn history(&self) -> Vec<Location> {
        self.history.borrow().clone()
    }
}

/// Whether a window `width_dp` wide shows two panes (`style::EXPANDED_MIN_WIDTH`).
pub fn is_expanded(width_dp: f32) -> bool {
    width_dp >= crate::style::EXPANDED_MIN_WIDTH
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(id: &str) -> Location {
        Location::Page {
            id: id.to_owned(),
            reveal: None,
        }
    }

    #[test]
    fn the_history_goes_back_in_order() {
        let nav = Navigation::new();
        let back = nav.can_go_back();
        let shown = nav.shown_page("shell/wallpaper");
        assert_eq!(nav.current.get(), Location::Start);
        assert!(!back.get());
        assert_eq!(shown.get().as_deref(), Some("shell/wallpaper"));
        assert!(!nav.back(), "back at the start");
        nav.open(page("compositor/gaps"));
        nav.open(page("compositor/gaps"));
        assert_eq!(nav.history(), vec![Location::Start]);
        nav.open_page(
            "advanced",
            Some(&KeyRef::new("/org/hyperde/hyperwm/general/border-size")),
        );
        assert!(back.get());
        assert_eq!(shown.get().as_deref(), Some("advanced"));
        assert!(nav.back());
        assert_eq!(nav.current.get(), page("compositor/gaps"));
        assert!(nav.back());
        assert_eq!(nav.current.get(), Location::Start);
        assert!(!back.get());
    }

    #[test]
    fn a_search_replaces_a_search_and_keeps_the_last_page() {
        let nav = Navigation::new();
        let shown = nav.shown_page("first");
        nav.open(page("compositor/decoration"));
        nav.open(Location::Search("bo".into()));
        nav.open(Location::Search("border".into()));
        assert_eq!(
            nav.history(),
            vec![Location::Start, page("compositor/decoration")]
        );
        assert_eq!(shown.get().as_deref(), Some("compositor/decoration"));
        assert!(nav.back());
        assert_eq!(nav.current.get(), page("compositor/decoration"));
    }

    #[test]
    fn two_panes_from_840_dp() {
        assert!(!is_expanded(839.0));
        assert!(is_expanded(840.0));
        assert!(is_expanded(1000.0));
        assert!(!is_expanded(600.0));
    }
}
