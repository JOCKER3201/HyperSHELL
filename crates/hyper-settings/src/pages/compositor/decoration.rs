// hyper-shell, no QML counterpart: the page "Decoration" (rounding, opacity, dimming, shadow, glow, blur and its variants, motion blur, wobble; docs/SETTINGS.md section 4.7).
//
// Which blur variants read which options was found in Hyprland 0.57.2's renderers (src/render/gl/blur/*.cpp, read
// for behaviour, BSD-3-Clause; src/render/gl/blur/Factory.cpp maps a variant to its provider):
//
// - `glass` (refraction, size, roughness): `Glass.cpp`'s `CGlassBlurMaterial::bindFinish` is the finishing step of the
//   frost and prism variants (`Factory.cpp`, `Prism.cpp`) and of every material derived from it, which call it first:
//   drops (`Drops.cpp`), heat shimmer (`HeatShimmer.cpp`) and aurora (`Aurora.cpp`).
// - `acrylic`: `Acrylic.cpp`, the acrylic variant only.
// - `drops`: `Drops.cpp`, the drops variant only.
// - `heat-shimmer`: `HeatShimmer.cpp`, the heat shimmer variant only.
// - `aurora`: `Aurora.cpp`, the aurora variant only.
// - `haze`: `Haze.cpp`, the haze variant only.
// - `ripple`: `Ripple.cpp`, the ripple variant only.
// - `water`: `Water.cpp`, the water variant only.
// - `fluid-jar`: `FluidJar.cpp`, the fluid jar variant only.
//
// The dual Kawase variant (`kawase`) reads none of them (`Kawase.cpp` reads size, passes, noise, contrast, brightness,
// vibrancy, which every blur uses).
//
// Owner: settings-pages-compositor.

use super::{is_one_of, on};
use crate::controls::{ControlKind, Unit};
use crate::page::{Condition, PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/decoration";

const VARIANT: &str = key!("decoration/blur/variant");
const BLUR: &str = key!("decoration/blur/enabled");

/// A blur option's row: enabled while blur is on.
fn blur(row: RowSpec) -> RowSpec {
    row.enabled_when(on(BLUR))
}

/// A blur variant's option: shown only while one of these variants is chosen, enabled while blur is on.
fn variant_row(row: RowSpec, variants: &[&'static str]) -> RowSpec {
    blur(row).visible_when(is_one_of(VARIANT, variants))
}

/// The page.
pub fn page() -> PageSpec {
    let glass = ["frost", "prism", "drops", "heat_shimmer", "aurora"];
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Decoration",
        summary: "Blur, shadows, rounding, opacity",
        icon: "blur_on",
        keywords: &["rounded corners", "transparency", "glass", "dim", "effects"],
        sections: vec![
            SectionSpec::new(
                "Corners",
                vec![
                    RowSpec::new(key!("decoration/rounding"), "Corner radius")
                        .summary("How much window corners are rounded")
                        .unit(Unit::Px),
                    RowSpec::new(key!("decoration/rounding-power"), "Corner shape")
                        .summary("2 is a circle; higher values are squarer")
                        .unit(Unit::None),
                ],
            ),
            SectionSpec::new(
                "Opacity",
                vec![
                    RowSpec::new(key!("decoration/active-opacity"), "Active windows")
                        .unit(Unit::Fraction),
                    RowSpec::new(key!("decoration/inactive-opacity"), "Inactive windows")
                        .unit(Unit::Fraction),
                    RowSpec::new(key!("decoration/fullscreen-opacity"), "Fullscreen windows")
                        .unit(Unit::Fraction),
                ],
            ),
            SectionSpec::new(
                "Dimming",
                vec![
                    RowSpec::new(key!("decoration/dim-inactive"), "Dim inactive windows")
                        .summary("Darken windows that are not focused"),
                    RowSpec::new(key!("decoration/dim-strength"), "Dimming strength")
                        .summary("How much inactive windows are darkened")
                        .unit(Unit::Fraction)
                        .enabled_when(on(key!("decoration/dim-inactive"))),
                    RowSpec::new(key!("decoration/dim-modal"), "Dim behind dialogs")
                        .summary("Darken the parent of a modal dialog"),
                    RowSpec::new(key!("decoration/dim-special"), "Dim behind special workspace")
                        .summary("How much the rest of the screen darkens while a special workspace is open")
                        .unit(Unit::Fraction),
                    RowSpec::new(key!("decoration/dim-around"), "Dim around a window")
                        .summary("How much the dim-around window rule darkens the screen")
                        .unit(Unit::Fraction),
                ],
            ),
            SectionSpec::new(
                "Screen shader",
                vec![
                    super::widgets::text_row(key!("decoration/screen-shader"), "Shader file", super::widgets::text_none)
                        .summary("Path of a shader applied to the whole screen after everything is drawn"),
                ],
            ),
            SectionSpec::new(
                "Shadow",
                vec![
                    RowSpec::new(key!("decoration/shadow/enabled"), "Window shadows")
                        .summary("Draw a shadow behind windows"),
                    shadow(RowSpec::new(key!("decoration/shadow/range"), "Size").unit(Unit::Px)),
                    shadow(
                        RowSpec::new(key!("decoration/shadow/render-power"), "Falloff")
                            .summary("Higher values make the shadow fade out faster"),
                    ),
                    shadow(
                        RowSpec::new(key!("decoration/shadow/sharp"), "Sharp edge")
                            .summary("A hard-edged shadow instead of a soft one"),
                    ),
                    shadow(
                        RowSpec::new(key!("decoration/shadow/color"), "Colour")
                            .summary("The shadow of the focused window; its alpha is the shadow's opacity"),
                    ),
                    shadow(
                        RowSpec::new(key!("decoration/shadow/color-inactive"), "Colour when inactive")
                            .summary("The shadow of windows that are not focused"),
                    ),
                    shadow(
                        RowSpec::new(key!("decoration/shadow/offset"), "Offset")
                            .summary("Move the shadow right and down")
                            .unit(Unit::Px),
                    ),
                    shadow(RowSpec::new(key!("decoration/shadow/scale"), "Scale").unit(Unit::Factor)),
                ],
            ),
            SectionSpec::new(
                "Glow",
                vec![
                    RowSpec::new(key!("decoration/glow/enabled"), "Window glow")
                        .summary("Draw a glow inside the edge of windows"),
                    glow(RowSpec::new(key!("decoration/glow/range"), "Size").unit(Unit::Px)),
                    glow(
                        RowSpec::new(key!("decoration/glow/render-power"), "Falloff")
                            .summary("Higher values make the glow fade out faster"),
                    ),
                    glow(
                        RowSpec::new(key!("decoration/glow/color"), "Colour")
                            .summary("The glow of the focused window; its alpha is the glow's opacity"),
                    ),
                    glow(
                        RowSpec::new(key!("decoration/glow/color-inactive"), "Colour when inactive")
                            .summary("The glow of windows that are not focused"),
                    ),
                ],
            ),
            SectionSpec::new(
                "Blur",
                vec![
                    RowSpec::new(key!("decoration/blur/enabled"), "Blur")
                        .summary("Blur what is behind translucent windows")
                        .keywords(&["frosted", "transparency", "background"]),
                    blur(
                        RowSpec::new(key!("decoration/blur/variant"), "Effect")
                            .summary("Variants add looks to the plain blur; animated ones use much more of the GPU")
                            .labels(&[
                                ("kawase", "Dual Kawase"),
                                ("frost", "Frost"),
                                ("ripple", "Ripple"),
                                ("drops", "Drops"),
                                ("water", "Water"),
                                ("fluid_jar", "Fluid jar"),
                                ("prism", "Prism"),
                                ("heat_shimmer", "Heat shimmer"),
                                ("acrylic", "Acrylic"),
                                ("aurora", "Aurora"),
                                ("haze", "Haze"),
                            ]),
                    ),
                    blur(
                        RowSpec::new(key!("decoration/blur/size"), "Distance")
                            .summary("How far the blur reaches")
                            .unit(Unit::Px),
                    ),
                    blur(
                        RowSpec::new(key!("decoration/blur/passes"), "Passes")
                            .summary("More passes blur more smoothly and cost more"),
                    ),
                    blur(
                        RowSpec::new(key!("decoration/blur/noise"), "Noise")
                            .summary("Grain added to the blurred background"),
                    ),
                    blur(RowSpec::new(key!("decoration/blur/contrast"), "Contrast")),
                    blur(RowSpec::new(key!("decoration/blur/brightness"), "Brightness")),
                    blur(
                        RowSpec::new(key!("decoration/blur/vibrancy"), "Vibrancy")
                            .summary("Raise the colour saturation of the blurred background"),
                    ),
                    blur(
                        RowSpec::new(key!("decoration/blur/vibrancy-darkness"), "Vibrancy in dark areas")
                            .summary("How strongly vibrancy applies to dark areas"),
                    ),
                    blur(
                        RowSpec::new(key!("decoration/blur/ignore-opacity"), "Ignore window opacity")
                            .summary("The blur layer is not made fainter by the window's own opacity"),
                    ),
                    blur(
                        RowSpec::new(key!("decoration/blur/new-optimizations"), "Extra optimisations")
                            .summary("Cheaper blur that gives the same picture in most cases"),
                    ),
                    blur(
                        RowSpec::new(key!("decoration/blur/xray"), "Floating windows see through tiled ones")
                            .summary("Floating windows blur the wallpaper, not the windows below them"),
                    ),
                    blur(
                        RowSpec::new(key!("decoration/blur/proportional"), "Proportional strength")
                            .summary("The blur is stronger where the pixels are more opaque"),
                    ),
                    blur(
                        RowSpec::new(key!("decoration/blur/special"), "Behind special workspaces")
                            .summary("Blur what is behind a special workspace; costs more"),
                    ),
                    blur(
                        RowSpec::new(key!("decoration/blur/popups"), "Pop-up menus")
                            .summary("Blur behind pop-ups such as right-click menus"),
                    ),
                    RowSpec::new(key!("decoration/blur/popups-ignorealpha"), "Pop-up transparency threshold")
                        .summary("Pixels fainter than this are not blurred")
                        .unit(Unit::Fraction)
                        .enabled_when(Condition::All(vec![on(BLUR), on(key!("decoration/blur/popups"))])),
                    blur(
                        RowSpec::new(key!("decoration/blur/input-methods"), "Input method windows")
                            .summary("Blur behind input method windows such as candidate lists"),
                    ),
                    RowSpec::new(
                        key!("decoration/blur/input-methods-ignorealpha"),
                        "Input method transparency threshold",
                    )
                    .summary("Pixels fainter than this are not blurred")
                    .unit(Unit::Fraction)
                    .enabled_when(Condition::All(vec![on(BLUR), on(key!("decoration/blur/input-methods"))])),
                ],
            ),
            SectionSpec::new(
                "Glass effect",
                vec![
                    variant_row(
                        RowSpec::new(key!("decoration/blur/glass/refraction"), "Refraction")
                            .summary("The most the glass bends what is behind it")
                            .unit(Unit::Px),
                        &glass,
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/glass/size"), "Pattern size").unit(Unit::Px),
                        &glass,
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/glass/roughness"), "Roughness")
                            .summary("How strongly the glass relief is shaded")
                            .unit(Unit::Fraction),
                        &glass,
                    ),
                ],
            )
            .footer("Used by frost, prism, drops, heat shimmer and aurora."),
            SectionSpec::new(
                "Acrylic",
                vec![
                    variant_row(
                        RowSpec::new(key!("decoration/blur/acrylic/refraction"), "Refraction")
                            .summary("The most the lens at the edge bends what is behind it")
                            .unit(Unit::Px),
                        &["acrylic"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/acrylic/bulb"), "Edge width")
                            .summary("The width of the curved edge")
                            .unit(Unit::Px),
                        &["acrylic"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/acrylic/clarity"), "Clarity")
                            .summary("How much of the sharp background shows through")
                            .unit(Unit::Fraction),
                        &["acrylic"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/acrylic/aberration"), "Colour fringing")
                            .summary("How far the colours separate at the edge"),
                        &["acrylic"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/acrylic/tint"), "Tint")
                            .summary("The colour of the acrylic; its alpha sets how much light it absorbs"),
                        &["acrylic"],
                    ),
                ],
            ),
            SectionSpec::new(
                "Drops",
                vec![variant_row(
                    RowSpec::new(key!("decoration/blur/drops/speed"), "Speed")
                        .summary("0 stops the animation; any animation uses much more of the GPU")
                        .unit(Unit::Factor),
                    &["drops"],
                )],
            ),
            SectionSpec::new(
                "Heat shimmer",
                vec![variant_row(
                    RowSpec::new(key!("decoration/blur/heat-shimmer/speed"), "Speed")
                        .summary("0 stops the animation; any animation uses more of the GPU")
                        .unit(Unit::Factor),
                    &["heat_shimmer"],
                )],
            ),
            SectionSpec::new(
                "Aurora",
                vec![
                    variant_row(
                        RowSpec::new(key!("decoration/blur/aurora/speed"), "Speed")
                            .summary("0 freezes the animation; any animation uses more of the GPU")
                            .unit(Unit::Factor),
                        &["aurora"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/aurora/intensity"), "Intensity")
                            .summary("How strongly the colours show")
                            .unit(Unit::Fraction),
                        &["aurora"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/aurora/color1"), "First colour")
                            .summary("The first curtain; its alpha is its share"),
                        &["aurora"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/aurora/color2"), "Second colour")
                            .summary("The second curtain; its alpha is its share"),
                        &["aurora"],
                    ),
                ],
            ),
            SectionSpec::new(
                "Haze",
                vec![
                    variant_row(
                        RowSpec::new(key!("decoration/blur/haze/intensity"), "Intensity")
                            .summary("How strong the pearly sheen is")
                            .unit(Unit::Fraction),
                        &["haze"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/haze/iridescence"), "Iridescence")
                            .summary("How strongly the sheen shifts in colour")
                            .unit(Unit::Fraction),
                        &["haze"],
                    ),
                ],
            ),
            SectionSpec::new(
                "Ripple",
                vec![
                    variant_row(
                        RowSpec::new(key!("decoration/blur/ripple/strength"), "Strength")
                            .summary("The most a ripple bends what is behind it")
                            .unit(Unit::Px),
                        &["ripple"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/ripple/radius"), "Radius")
                            .summary("How far a click's ripple spreads")
                            .unit(Unit::Px),
                        &["ripple"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/ripple/width"), "Wave width").unit(Unit::Px),
                        &["ripple"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/ripple/duration"), "Duration")
                            .unit(Unit::Seconds),
                        &["ripple"],
                    ),
                ],
            ),
            SectionSpec::new(
                "Water",
                vec![
                    variant_row(
                        RowSpec::new(key!("decoration/blur/water/strength"), "Strength")
                            .summary("The most the water bends what is behind it")
                            .unit(Unit::Px),
                        &["water"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/water/radius"), "Pointer radius")
                            .summary("How large an area the pointer disturbs")
                            .unit(Unit::Px),
                        &["water"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/water/speed"), "Wave speed"),
                        &["water"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/water/damping"), "Damping")
                            .summary("How quickly the waves die down"),
                        &["water"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/water/duration"), "Longest animation")
                            .unit(Unit::Seconds),
                        &["water"],
                    ),
                ],
            ),
            SectionSpec::new(
                "Fluid jar",
                vec![
                    variant_row(
                        RowSpec::new(key!("decoration/blur/fluid-jar/color"), "Fluid colour"),
                        &["fluid_jar"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/fluid-jar/fill-amount"), "Fill level")
                            .unit(Unit::Fraction),
                        &["fluid_jar"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/fluid-jar/speed"), "Speed").unit(Unit::Factor),
                        &["fluid_jar"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/fluid-jar/mass"), "Mass")
                            .summary("How heavy the fluid feels"),
                        &["fluid_jar"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/fluid-jar/turbulence"), "Turbulence")
                            .unit(Unit::Factor),
                        &["fluid_jar"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/fluid-jar/distortion"), "Distortion")
                            .summary("How much the fluid bends what is behind it")
                            .unit(Unit::Factor),
                        &["fluid_jar"],
                    ),
                    variant_row(
                        RowSpec::new(key!("decoration/blur/fluid-jar/precision"), "Simulation precision")
                            .summary("2× is a good balance, 4× is expensive and 8× is extreme")
                            .unit(Unit::Factor),
                        &["fluid_jar"],
                    ),
                ],
            ),
            SectionSpec::new(
                "Motion blur",
                vec![
                    RowSpec::new(key!("decoration/motion-blur/enabled"), "Motion blur")
                        .summary("Blur windows while they move or resize"),
                    RowSpec::new(key!("decoration/motion-blur/samples"), "Samples")
                        .summary("More samples look smoother and cost more")
                        .enabled_when(on(key!("decoration/motion-blur/enabled"))),
                ],
            ),
            SectionSpec::new(
                "Wobble",
                vec![
                    RowSpec::new(key!("decoration/wobble/enabled"), "Wobbly windows")
                        .summary("Windows deform like jelly while they move or resize"),
                    wobble(
                        RowSpec::new(key!("decoration/wobble/mesh"), "Mesh detail")
                            .summary("Vertices along each edge"),
                    ),
                    wobble(
                        RowSpec::new(key!("decoration/wobble/intensity"), "Intensity")
                            .summary("How strongly movement deforms the window"),
                    ),
                    wobble(
                        RowSpec::new(key!("decoration/wobble/stiffness"), "Spring stiffness")
                            .control(ControlKind::spin_box(0.0001, 1000.0, 1.0, Unit::None)),
                    ),
                    wobble(
                        RowSpec::new(key!("decoration/wobble/damping"), "Spring damping")
                            .control(ControlKind::spin_box(0.0, 1000.0, 1.0, Unit::None)),
                    ),
                    wobble(
                        RowSpec::new(key!("decoration/wobble/mass"), "Spring mass")
                            .control(ControlKind::spin_box(0.0001, 1000.0, 0.1, Unit::None)),
                    ),
                    wobble(
                        RowSpec::new(key!("decoration/wobble/value-epsilon"), "Position tolerance")
                            .summary("Below this offset the window counts as at rest")
                            .control(ControlKind::spin_box(0.0, 100.0, 0.05, Unit::None)),
                    ),
                    wobble(
                        RowSpec::new(key!("decoration/wobble/velocity-epsilon"), "Speed tolerance")
                            .summary("Below this speed the window counts as at rest")
                            .control(ControlKind::spin_box(0.0, 1000.0, 0.1, Unit::None)),
                    ),
                ],
            ),
        ],
    }
}

/// A shadow option: enabled while shadows are on.
fn shadow(row: RowSpec) -> RowSpec {
    row.enabled_when(on(key!("decoration/shadow/enabled")))
}

/// A glow option: enabled while the glow is on.
fn glow(row: RowSpec) -> RowSpec {
    row.enabled_when(on(key!("decoration/glow/enabled")))
}

/// A wobble option: enabled while wobbly windows are on.
fn wobble(row: RowSpec) -> RowSpec {
    row.enabled_when(on(key!("decoration/wobble/enabled")))
}
