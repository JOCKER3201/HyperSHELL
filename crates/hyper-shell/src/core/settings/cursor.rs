// hyper-shell, no QML counterpart: the cursor theme and size of hyper-shell.lua (`appearance.cursor_theme`,
// `appearance.cursor_size`), which the shell applies to the compositor at its start and on every change (settings
// specification, section 7.3). The GTK bridge leaves the two dconf keys alone: the compositor's own cursor sync writes
// them when its theme changes, so it stays their only writer.

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::reactive::Subscription;
use hypertk::settings::{LuaSettings, SettingError};
use hypertk::{Prop, Setting};

use super::bind_key;

/// The key of the cursor theme.
pub const THEME_KEY: &str = "appearance.cursor_theme";
/// The key of the cursor size, in pixels.
pub const SIZE_KEY: &str = "appearance.cursor_size";
/// The size the compositor takes when the key holds none it accepts (0 or less).
const FALLBACK_SIZE: i32 = 24;

/// The cursor settings followed while the value lives: `apply(theme, size)` runs once at the start and after every
/// change of either key (a change of both in one generation applies once).
pub struct CursorTheme {
    _theme: Setting<String>,
    _size: Setting<i32>,
    _subscriptions: Vec<Subscription>,
}

impl CursorTheme {
    /// Follows the two keys of `source`; `apply` gets the theme and a positive size.
    pub fn follow(
        source: &LuaSettings,
        apply: impl Fn(&str, i32) + 'static,
    ) -> Result<CursorTheme, SettingError> {
        let theme: Setting<String> = bind_key(source, THEME_KEY)?;
        let size: Setting<i32> = bind_key(source, SIZE_KEY)?;
        let applier = Rc::new(Applier {
            theme: theme.prop().clone(),
            size: size.prop().clone(),
            applied: RefCell::new(None),
            apply: Box::new(apply),
        });
        applier.apply();
        let subscriptions = vec![
            {
                let applier = applier.clone();
                theme.prop().on_change(move |_| applier.apply())
            },
            {
                let applier = applier.clone();
                size.prop().on_change(move |_| applier.apply())
            },
        ];
        Ok(CursorTheme {
            _theme: theme,
            _size: size,
            _subscriptions: subscriptions,
        })
    }
}

/// What applies a theme and a size to the compositor.
type ApplyFn = dyn Fn(&str, i32);

/// What applies the two props, once per distinct value.
struct Applier {
    theme: Prop<String>,
    size: Prop<i32>,
    applied: RefCell<Option<(String, i32)>>,
    apply: Box<ApplyFn>,
}

impl Applier {
    fn apply(&self) {
        let theme = self.theme.get_untracked();
        let mut size = self.size.get_untracked();
        if size <= 0 {
            log::warn!(
                "settings: {SIZE_KEY} {size} is no size; the cursor is {FALLBACK_SIZE} pixels"
            );
            size = FALLBACK_SIZE;
        }
        let value = (theme, size);
        if self.applied.borrow().as_ref() == Some(&value) {
            return;
        }
        (self.apply)(&value.0, value.1);
        self.applied.replace(Some(value));
    }
}

#[cfg(test)]
mod tests {
    use hypertk::core::EventLoop;

    use super::*;
    use crate::core::settings::testing::{LuaFixture, run_until};

    #[test]
    fn the_cursor_is_applied_at_the_start_and_on_every_change() {
        let fixture = LuaFixture::new("settings-cursor");
        fixture.write(
            "hyper-shell.lua",
            "hypershell.config{ appearance = { cursor_theme = \"Example\", cursor_size = 32 } }\n",
        );
        let event_loop = EventLoop::new().unwrap();
        let source = fixture.attached_source(&event_loop);
        let calls: Rc<RefCell<Vec<(String, i32)>>> = Rc::default();
        let _cursor = {
            let calls = calls.clone();
            CursorTheme::follow(&source, move |theme, size| {
                calls.borrow_mut().push((theme.to_owned(), size));
            })
            .unwrap()
        };
        assert_eq!(*calls.borrow(), [("Example".to_owned(), 32)]);
        // An edit of both keys in one save applies once.
        fixture.write(
            "hyper-shell.lua",
            "hypershell.config{ appearance = { cursor_theme = \"Other\", cursor_size = 48 } }\n",
        );
        run_until(&event_loop, "the new cursor", || calls.borrow().len() >= 2);
        assert_eq!(calls.borrow().last(), Some(&("Other".to_owned(), 48)));
        // Without a value the built-in defaults apply.
        fixture.write("hyper-shell.lua", "");
        run_until(&event_loop, "the default cursor", || {
            calls.borrow().last() == Some(&("Adwaita".to_owned(), 24))
        });
        let distinct = calls.borrow().len();
        assert!(distinct <= 4, "{:?}", calls.borrow());
    }

    #[test]
    fn a_size_the_compositor_refuses_is_replaced() {
        let fixture = LuaFixture::new("settings-cursor-size");
        fixture.write(
            "hyper-shell.lua",
            "hypershell.config{ appearance = { cursor_size = 0 } }\n",
        );
        let calls: Rc<RefCell<Vec<(String, i32)>>> = Rc::default();
        let _cursor = {
            let calls = calls.clone();
            CursorTheme::follow(&fixture.source(), move |theme, size| {
                calls.borrow_mut().push((theme.to_owned(), size));
            })
            .unwrap()
        };
        assert_eq!(*calls.borrow(), [("Adwaita".to_owned(), FALLBACK_SIZE)]);
    }
}
