// hyper-shell, no QML counterpart: the page "Developer" (debug overlays, logging, damage tracking, error reporting; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/developer";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Developer",
        summary: "Debug overlays, logging, damage",
        icon: "code",
        keywords: &["debug", "log", "overlay", "damage", "crash", "opengl", "troubleshoot"],
        sections: vec![
            SectionSpec::new(
                "Overlays",
                vec![
                    RowSpec::new(key!("debug/overlay"), "Performance overlay")
                        .summary("Draw frame timings on every monitor"),
                    RowSpec::new(key!("debug/damage-blink"), "Flash damaged areas")
                        .summary("Briefly colour every region that is redrawn"),
                    RowSpec::new(key!("debug/pass"), "Render pass debugging")
                        .summary("Show the render passes of each frame"),
                ],
            ),
            SectionSpec::new(
                "Logging",
                vec![
                    RowSpec::new(key!("debug/disable-logs"), "No log file")
                        .summary("Do not write the compositor's log to a file"),
                    RowSpec::new(key!("debug/disable-time"), "No time stamps")
                        .summary("Leave the time out of log lines"),
                    RowSpec::new(key!("debug/enable-stdout-logs"), "Log to standard output")
                        .summary("Also print the log to the compositor's output"),
                    RowSpec::new(key!("debug/colored-stdout-logs"), "Coloured standard output")
                        .summary("Use colours in the log on standard output"),
                    RowSpec::new(key!("debug/log-damage"), "Log damage")
                        .summary("Write the damaged regions to the log"),
                    RowSpec::new(key!("debug/gl-debugging"), "OpenGL debugging")
                        .summary("Check for OpenGL errors and report them"),
                ],
            ),
            SectionSpec::new(
                "Damage tracking",
                vec![
                    RowSpec::new(key!("debug/damage-tracking"), "Redraw")
                        .summary("How much of the screen is redrawn each frame")
                        .labels(&[
                            ("disable", "Everything, every frame"),
                            ("monitor", "Whole monitors that changed"),
                            ("full", "Only the changed parts"),
                        ]),
                    RowSpec::new(key!("debug/vfr"), "Variable frame rate")
                        .summary("Only draw frames when something changes; turn off only when debugging"),
                    RowSpec::new(key!("debug/render-solitary-wo-damage"), "Render a lone window without damage")
                        .summary("Draw a solitary window even when nothing changed"),
                    RowSpec::new(key!("debug/invalidate-buffers"), "Invalidate buffers")
                        .summary("Allow the GPU to discard buffer contents it no longer needs")
                        .labels(&[("disable", "Disabled"), ("enable", "Enabled")]),
                    RowSpec::new(key!("debug/invalidate-fp16"), "Invalidate 16-bit buffers")
                        .summary("Deprecated: does nothing; use the setting above")
                        .labels(&[("disable", "Disabled"), ("enable", "Enabled"), ("auto", "Auto")]),
                    RowSpec::new(key!("debug/ds-handle-same-buffer"), "Direct scanout with an unchanged buffer")
                        .summary("A special case for direct scanout when the buffer was not modified"),
                    RowSpec::new(key!("debug/ds-handle-same-buffer-fifo"), "Release the frame lock too")
                        .summary("Also unlock the frame queue in that case"),
                ],
            ),
            SectionSpec::new(
                "Errors and checks",
                vec![
                    RowSpec::new(key!("debug/suppress-errors"), "Hide configuration errors")
                        .summary("Do not show configuration parsing errors"),
                    RowSpec::new(key!("debug/error-limit"), "Errors shown")
                        .summary("The most configuration errors that are displayed"),
                    RowSpec::new(key!("debug/error-position"), "Error bar position")
                        .labels(&[("top", "Top"), ("bottom", "Bottom")]),
                    RowSpec::new(key!("debug/disable-scale-checks"), "Skip scale checks")
                        .summary("Do not verify the scale factors given to monitors"),
                    RowSpec::new(key!("debug/full-cm-proto"), "Claim full colour management support")
                        .summary("Report every feature of the colour management protocol; needs a restart"),
                    RowSpec::new(key!("debug/manual-crash"), "Crash on demand")
                        .summary("Set to 1 and back to 0 to crash the compositor, for testing crash handling"),
                ],
            ),
        ],
    }
}
