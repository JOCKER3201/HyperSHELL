// hyper-shell, no QML counterpart: the page "Rendering" (tearing, scanout, colour management, buffers, OpenGL, XWayland; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::on;
use crate::controls::ChoiceStyle;
use crate::controls::{ControlKind, Unit};
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/rendering";

/// The labels of the keys with the nicks `disable`, `enable` and `auto`.
const TRISTATE: &[(&str, &str)] = &[
    ("disable", "Disabled"),
    ("enable", "Enabled"),
    ("auto", "Auto"),
];

/// The page.
pub fn page() -> PageSpec {
    let colour = || on(key!("render/cm-enabled"));
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Rendering",
        summary: "Tearing, scanout, colour, XWayland",
        icon: "hdr_on",
        keywords: &["hdr", "color management", "tearing", "vsync", "direct scanout", "xwayland", "gpu", "fp16"],
        sections: vec![
            SectionSpec::new(
                "Frame timing",
                vec![
                    RowSpec::new(key!("general/allow-tearing"), "Allow tearing")
                        .summary("Let fullscreen apps that ask for it present frames without waiting for vertical sync"),
                    RowSpec::new(key!("render/direct-scanout"), "Direct scanout")
                        .summary("Send a fullscreen app's frames to the screen without compositing")
                        .labels(TRISTATE),
                    RowSpec::new(key!("render/new-render-scheduling"), "New render scheduling")
                        .summary("May raise the frame rate on weaker hardware"),
                    RowSpec::new(key!("render/async-commit"), "Asynchronous commits")
                        .summary("Submit eligible output commits without waiting"),
                    RowSpec::new(key!("render/commit-timing-enabled"), "Commit timing protocol")
                        .summary("Needs a restart to take effect"),
                    RowSpec::new(key!("render/not-shown-fifo-lock"), "Hidden surfaces and frame pacing")
                        .summary("Which surfaces are held to the frame clock")
                        .labels(&[
                            ("always", "All surfaces"),
                            ("ignore_unfocused", "Not unfocused windows that keep rendering"),
                            ("never", "Not hidden surfaces"),
                        ]),
                    RowSpec::new(key!("misc/render-unfocused-fps"), "Unfocused frame rate")
                        .summary("The most frames per second windows that keep rendering in the background get")
                        .unit(Unit::Hertz),
                ],
            ),
            SectionSpec::new(
                "Colour management",
                vec![
                    RowSpec::new(key!("render/cm-enabled"), "Colour management")
                        .summary("Needs a restart to take full effect"),
                    RowSpec::new(key!("render/cm-auto-hdr"), "Switch to HDR automatically")
                        .summary("Use an HDR mode while a fullscreen app shows HDR content")
                        .labels(&[
                            ("disable", "Never"),
                            ("hdr", "Use HDR"),
                            ("hdredid", "Use HDR with the monitor's own values"),
                        ])
                        .enabled_when(colour()),
                    RowSpec::new(key!("render/cm-sdr-eotf"), "Transfer function for SDR")
                        .summary("How SDR apps are shown on an HDR screen")
                        .control(ControlKind::choice(
                            &[
                                ("default", "Default"),
                                ("auto", "Automatic"),
                                ("srgb", "sRGB"),
                                ("gamma22", "Gamma 2.2"),
                                ("gamma22force", "Gamma 2.2, forced"),
                            ],
                            ChoiceStyle::Menu,
                        ))
                        .enabled_when(colour()),
                    RowSpec::new(key!("render/non-shader-cm"), "Colour management without shaders")
                        .summary("Do colour management in the display hardware where possible")
                        .labels(&[
                            ("disable", "Never"),
                            ("always", "Always"),
                            ("ondemand", "When needed"),
                            ("ignore", "Ignore"),
                        ])
                        .enabled_when(colour()),
                    RowSpec::new(key!("render/non-shader-cm-interop"), "Together with colour matrices")
                        .summary("How hardware colour management combines with tools such as night light")
                        .labels(TRISTATE)
                        .enabled_when(colour()),
                    RowSpec::new(key!("render/ctm-animation"), "Fade colour changes")
                        .summary("Animate changes of the colour matrix")
                        .labels(TRISTATE),
                    RowSpec::new(key!("render/send-content-type"), "Report content type")
                        .summary("Tell the monitor what is shown so it can switch its picture mode"),
                    RowSpec::new(key!("render/icc-vcgt-enabled"), "Send gamma ramps from ICC profiles")
                        .summary("Send the profile's calibration curves to the display hardware"),
                    RowSpec::new(key!("quirks/prefer-hdr"), "Prefer HDR")
                        .summary("Use an HDR mode when it is available")
                        .labels(&[("disable", "No"), ("enable", "Yes"), ("gamescope_only", "Only for Gamescope")]),
                    RowSpec::new(key!("experimental/wp-cm-1-2"), "Colour management protocol, version 2")
                        .summary("Offer version 2 of the colour management protocol to apps"),
                ],
            ),
            SectionSpec::new(
                "Buffers",
                vec![
                    RowSpec::new(key!("render/use-fp16"), "16-bit floating point buffer")
                        .summary("Experimental: render in a higher-precision internal buffer")
                        .labels(TRISTATE),
                    RowSpec::new(key!("render/fp16-sdr-tf"), "Transfer function in that buffer")
                        .summary("For SDR content in the 16-bit buffer")
                        .labels(&[("monitor", "The monitor's"), ("linear", "Linear")]),
                    RowSpec::new(key!("render/keep-unmodified-copy"), "Keep an unmodified copy")
                        .summary("Keep a copy of each SDR frame without adjustments for screen sharing")
                        .labels(TRISTATE),
                    RowSpec::new(key!("misc/screencopy-force-8b"), "8-bit screen capture")
                        .summary("Capture the screen in 8 bits per channel"),
                    RowSpec::new(key!("render/expand-undersized-textures"), "Stretch undersized textures")
                        .summary("Enlarge textures that have not resized yet to fill the window"),
                    RowSpec::new(key!("render/xp-mode"), "Skip the back buffer")
                        .summary("Disable the back buffer and bottom layer rendering"),
                    RowSpec::new(key!("render/use-shader-blur-blend"), "Blurred background blending")
                        .summary("Experimental blending of the blurred background"),
                    RowSpec::new(key!("quirks/skip-non-kms-dmabuf-formats"), "Hide formats the display cannot use")
                        .summary("Do not report buffer formats that cannot be shown directly"),
                ],
            ),
            SectionSpec::new(
                "OpenGL",
                vec![
                    RowSpec::new(key!("opengl/nvidia-anti-flicker"), "NVIDIA anti-flicker")
                        .summary("Fewer flickers on NVIDIA GPUs, at the cost of possible dropped frames on weaker ones"),
                ],
            ),
            SectionSpec::new(
                "XWayland",
                vec![
                    RowSpec::new(key!("xwayland/enabled"), "Run X11 apps")
                        .summary("Allow programs that use X11"),
                    RowSpec::new(key!("xwayland/use-nearest-neighbor"), "Pixelated scaling")
                        .summary("X11 apps look pixelated instead of blurry when scaled")
                        .enabled_when(on(key!("xwayland/enabled"))),
                    RowSpec::new(key!("xwayland/force-zero-scaling"), "No scaling")
                        .summary("Give X11 windows a scale of 1 on scaled screens")
                        .enabled_when(on(key!("xwayland/enabled"))),
                    RowSpec::new(key!("xwayland/create-abstract-socket"), "Abstract socket")
                        .summary("Also create the abstract Unix socket for the X server")
                        .enabled_when(on(key!("xwayland/enabled"))),
                ],
            ),
        ],
    }
}
