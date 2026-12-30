// Ported from hyper-shell (Apache-2.0):
//   Modules/Navigation/gesture.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: only the bottom gesture area's height is left of the module. Its state machine (the swipe's velocity, pause
// detection and outcomes after AOSP Launcher3's quickstep) served the shell's own Navigation and Recents modules, which
// are gone: inside HyperWM a swipe from the bottom edge is the compositor's gesture, and its home and overview
// outcomes are HyperWM's.

// The bottom gesture area's height (frameworks/base NavigationBarModeGesturalOverlay, navigation_bar_gesture_height,
// copyright The Android Open Source Project, Apache License 2.0): the band at the bottom edge where a swipe is the
// compositor's navigation gesture, which all apps keeps clear of.
pub const GESTURE_HEIGHT_DP: f64 = 32.0;
