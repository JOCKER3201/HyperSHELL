// Ported from hyper-shell (Apache-2.0):
//   Modules/Frame/EdgeExclusion.qml
// See LICENSES/Apache-2.0.txt.
//
// EdgeExclusion.qml is from DankMaterialShell (Widgets/EdgeExclusion.qml), copyright (c) 2025 Avenge Media LLC, MIT
// license (LICENSES/MIT-DankMaterialShell.txt).
//
// PORT: `implicitWidth: 1`, `implicitHeight: 1` are the requested size with 0 in a dimension anchored on both sides,
// as Quickshell's layer surface sends it, so that the anchors stretch the surface; `mask: Region {}` is an empty input
// region; `visible` is `Window::visible`.
//
// Owner: shell-surfaces.

use std::rc::Rc;

use hypertk::core::geom::{Color, Size};
use hypertk::{Anchors, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, Prop};

use crate::context::Shell;

/// The edge a surface keeps windows off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExclusionEdge {
    Top,
    Bottom,
    Left,
    Right,
}

impl ExclusionEdge {
    /// "top", "bottom", "left", "right" (ScreenShell's model, in this order).
    pub const ALL: [ExclusionEdge; 4] = [
        ExclusionEdge::Top,
        ExclusionEdge::Bottom,
        ExclusionEdge::Left,
        ExclusionEdge::Right,
    ];

    #[allow(dead_code)] // ScreenShell's model names; read by no P1 file.
    pub fn name(self) -> &'static str {
        match self {
            ExclusionEdge::Top => "top",
            ExclusionEdge::Bottom => "bottom",
            ExclusionEdge::Left => "left",
            ExclusionEdge::Right => "right",
        }
    }
}

/// The namespace of the exclusion surfaces.
pub const NAMESPACE: &str = "hyper-shell:frame-exclusion";

/// The anchors of an edge's surface: `top: edge != bottom`, `bottom: edge != top`, `left: edge != right`, `right: edge
/// != left`.
pub fn anchors_of(edge: ExclusionEdge) -> Anchors {
    let mut anchors = Anchors::NONE;
    if edge != ExclusionEdge::Bottom {
        anchors = anchors | Anchors::TOP;
    }
    if edge != ExclusionEdge::Top {
        anchors = anchors | Anchors::BOTTOM;
    }
    if edge != ExclusionEdge::Right {
        anchors = anchors | Anchors::LEFT;
    }
    if edge != ExclusionEdge::Left {
        anchors = anchors | Anchors::RIGHT;
    }
    anchors
}

/// The size a 1 x 1 surface asks for with `anchors`: 0 in a dimension anchored on both sides (Quickshell's layer
/// surface: the compositor stretches it), else 1.
pub fn requested_size(anchors: Anchors) -> Size {
    let both = |a: Anchors, b: Anchors| anchors.0 & a.0 != 0 && anchors.0 & b.0 != 0;
    Size::new(
        if both(Anchors::LEFT, Anchors::RIGHT) {
            0.0
        } else {
            1.0
        },
        if both(Anchors::TOP, Anchors::BOTTOM) {
            0.0
        } else {
            1.0
        },
    )
}

/// `exclusiveZone: Math.ceil(size)`.
pub fn exclusive_zone(size: f64) -> i32 {
    size.ceil() as i32
}

/// Keeps windows off an edge of the screen: an invisible, click-through 1 x 1 surface on the top layer, anchored to the
/// edge and both sides along it (`top: edge != bottom`, `bottom: edge != top`, `left: edge != right`, `right: edge !=
/// left`), with the exclusive zone `ceil(size)`, namespace `hyper-shell:frame-exclusion`, shown while `size > 0`.
#[allow(dead_code)] // Contract members that later phases read.
pub struct EdgeExclusion {
    pub window: LayerWindow,
    pub edge: ExclusionEdge,
    /// `size`: the caller binds it (ScreenShell).
    pub size: Prop<f64>,
}

impl EdgeExclusion {
    /// A surface on the output `screen_name`, `size` 0 (hidden) until bound.
    pub fn new(
        shell: &Shell,
        screen_name: &str,
        edge: ExclusionEdge,
    ) -> Result<Rc<EdgeExclusion>, hypertk::Error> {
        let size = Prop::new(0.0);
        let anchors = anchors_of(edge);
        let window = LayerWindow::new(
            shell.app(),
            LayerWindowOptions {
                layer: Layer::Top,
                anchors,
                size: requested_size(anchors),
                exclusive_zone: 0,
                keyboard: KeyboardInteractivity::None,
                namespace: NAMESPACE.to_owned(),
                output: Some(screen_name.to_owned()),
                ..LayerWindowOptions::default()
            },
        )?;
        window.window().color().set(Color::TRANSPARENT);
        window.window().input_region().set(Some(Vec::new()));
        {
            let size = size.clone();
            window
                .props()
                .exclusive_zone
                .bind(move || exclusive_zone(size.get()));
        }
        {
            let size = size.clone();
            window.window().visible().bind(move || size.get() > 0.0);
        }
        Ok(Rc::new(EdgeExclusion { window, edge, size }))
    }

    pub fn close(&self) {
        self.window.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_per_edge() {
        let top = anchors_of(ExclusionEdge::Top);
        assert_eq!(top, Anchors::TOP | Anchors::LEFT | Anchors::RIGHT);
        assert_eq!(
            anchors_of(ExclusionEdge::Bottom),
            Anchors::BOTTOM | Anchors::LEFT | Anchors::RIGHT
        );
        assert_eq!(
            anchors_of(ExclusionEdge::Left),
            Anchors::TOP | Anchors::BOTTOM | Anchors::LEFT
        );
        assert_eq!(
            anchors_of(ExclusionEdge::Right),
            Anchors::TOP | Anchors::BOTTOM | Anchors::RIGHT
        );
        // Stretched along the edge, 1 px across it.
        assert_eq!(requested_size(top), Size::new(0.0, 1.0));
        assert_eq!(
            requested_size(anchors_of(ExclusionEdge::Right)),
            Size::new(1.0, 0.0)
        );
        let names: Vec<_> = ExclusionEdge::ALL.iter().map(|e| e.name()).collect();
        assert_eq!(names, ["top", "bottom", "left", "right"]);
    }

    #[test]
    fn zone_is_the_ceiling() {
        assert_eq!(exclusive_zone(0.0), 0);
        assert_eq!(exclusive_zone(24.0), 24);
        assert_eq!(exclusive_zone(24.2), 25);
        assert_eq!(exclusive_zone(36.000_1), 37);
    }
}
