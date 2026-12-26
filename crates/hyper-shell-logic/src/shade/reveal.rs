// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/reveal.js
//   tests/qml/tst_reveal.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: `flickableOf` walks the parents of a QML item to the Flickable around it, and `reveal` reads the item's place
// in that Flickable's content: in the Rust shell the scrolling view of HyperTK's toolkit finds the view around a
// focused item (phase P2; the `flickableOf` assertions of `test_reveal` move there with it). Here the Flickable is
// a `Scroll` (its height, content height and `contentY`) and `reveal` takes the item's place in its content.

// Keeps what has the keyboard focus in view: an item inside a scrolling Flickable (the edit mode's library, quick
// settings scrolling in the shade) that gets the focus scrolls into it with a margin for its focus ring, as a
// ScrollView brings a focused child into view. revealY is pure and tested in tst_reveal.qml.

// The contentY of a view `height` high over content `contentHeight` high that shows the span [top, bottom] (content
// coordinates) with `margin` around it, moving from `contentY` as little as it can; a span taller than the view shows
// its top.
pub fn reveal_y(
    content_y: f64,
    height: f64,
    content_height: f64,
    top: f64,
    bottom: f64,
    margin: f64,
) -> f64 {
    let max = 0.0_f64.max(content_height - height);
    let mut y = content_y;
    if bottom + margin > y + height {
        y = bottom + margin - height;
    }
    if top - margin < y {
        y = top - margin;
    }
    0.0_f64.max(max.min(y))
}

/// A scrolling view: the part of a Flickable `reveal` reads and writes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scroll {
    pub height: f64,
    pub content_height: f64,
    pub content_y: f64,
}

// Scrolls the Flickable around `item` so that it shows, `margin` px around it. `top` is the item's place in the
// Flickable's content (`item.mapToItem(flick.contentItem, 0, 0).y`), `item_height` its height.
pub fn reveal(flick: &mut Scroll, top: f64, item_height: f64, margin: f64) {
    if flick.content_height <= flick.height {
        return;
    }
    flick.content_y = reveal_y(
        flick.content_y,
        flick.height,
        flick.content_height,
        top,
        top + item_height,
        margin,
    );
}

#[cfg(test)]
mod tests {
    use super as reveal;
    use super::Scroll;
    use crate::test_util::assert_close;

    // What has the keyboard focus scrolls into view: the library's entries, tiles in a scrolling shade.

    #[test]
    fn reveal_y() {
        // A view 100 high over 400: an item in view stays where it is.
        assert_close(reveal::reveal_y(0.0, 100.0, 400.0, 20.0, 60.0, 8.0), 0.0);
        // Below the view: scrolled so that its bottom and the margin show.
        assert_close(reveal::reveal_y(0.0, 100.0, 400.0, 150.0, 190.0, 8.0), 98.0);
        // Above the view: its top and the margin show.
        assert_close(
            reveal::reveal_y(200.0, 100.0, 400.0, 150.0, 190.0, 8.0),
            142.0,
        );
        // Never past the content's ends.
        assert_close(
            reveal::reveal_y(0.0, 100.0, 400.0, 360.0, 400.0, 8.0),
            300.0,
        );
        assert_close(reveal::reveal_y(50.0, 100.0, 400.0, 2.0, 40.0, 8.0), 0.0);
        // Taller than the view: its top shows.
        assert_close(
            reveal::reveal_y(0.0, 100.0, 400.0, 120.0, 300.0, 8.0),
            112.0,
        );
        // Content that fits does not scroll.
        assert_close(reveal::reveal_y(0.0, 100.0, 80.0, 20.0, 60.0, 8.0), 0.0);
    }

    // A Flickable 100 high over a column of ten items 40 high.
    #[test]
    fn reveal() {
        let mut flick = Scroll {
            height: 100.0,
            content_height: 400.0,
            content_y: 0.0,
        };
        reveal::reveal(&mut flick, 7.0 * 40.0, 40.0, 4.0);
        assert_close(flick.content_y, 7.0 * 40.0 + 40.0 + 4.0 - 100.0);
        reveal::reveal(&mut flick, 40.0, 40.0, 4.0);
        assert_close(flick.content_y, 36.0);
        // Content that fits is not scrolled.
        let mut fits = Scroll {
            height: 100.0,
            content_height: 80.0,
            content_y: 0.0,
        };
        reveal::reveal(&mut fits, 40.0, 40.0, 4.0);
        assert_close(fits.content_y, 0.0);
    }
}
