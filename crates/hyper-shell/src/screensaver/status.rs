// Ported from mpvbackground 0.0.1 (MIT):
//   crates/daemon/src/app.rs (status_json)
// See LICENSES/MIT-mpvbackground.txt.
//
// PORT: the answer of `hyper-shell ipc screensaver status`, written as `ipc::js_json` writes JSON (compact, members
// sorted as serde_json's map sorts them: the order mpvbackground's answer had); `idle_timeout_secs` is the idle
// policy's timeout of the power source.
//
// Owner: p5-screensaver.

/// What `status` reports of the screensaver.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScreensaverFacts {
    pub enabled: bool,
    /// `waiting`, `gated`, `shown`.
    pub state: &'static str,
    pub forced: bool,
    /// The connected outputs it covers.
    pub outputs: Vec<String>,
    /// The outputs with a screensaver window now.
    pub shown_on: Vec<String>,
    pub video: Option<String>,
    pub video_hdr: bool,
    /// `Notice::describe`, or `None`.
    pub notice: Option<String>,
    /// Open gamepads while gamepad activity counts, else 0.
    pub gamepads: usize,
    pub manual_control: bool,
    pub idle_timeout_secs: u32,
    pub color_management: bool,
}

/// `{"color_management", "forced", "gamepads", "idle_timeout_secs", "manual_control", "notice", "outputs",
/// "screensaver_enabled", "shown_on", "state", "video", "video_hdr", "wallpaper"}`.
pub fn status_value(facts: &ScreensaverFacts, wallpaper: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "color_management": facts.color_management,
        "forced": facts.forced,
        "gamepads": facts.gamepads,
        "idle_timeout_secs": facts.idle_timeout_secs,
        "manual_control": facts.manual_control,
        "notice": facts.notice,
        "outputs": facts.outputs,
        "screensaver_enabled": facts.enabled,
        "shown_on": facts.shown_on,
        "state": facts.state,
        "video": facts.video,
        "video_hdr": facts.video_hdr,
        "wallpaper": wallpaper,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    /// mpvbackground's sample answer (DESIGN.md, "Control socket"), with the members its status_json added later
    /// (`screensaver_enabled`, `wallpaper`).
    fn sample() -> ScreensaverFacts {
        ScreensaverFacts {
            enabled: true,
            state: "waiting",
            forced: false,
            outputs: vec!["DP-3".to_owned()],
            shown_on: Vec::new(),
            video: Some("/path".to_owned()),
            video_hdr: true,
            notice: None,
            gamepads: 0,
            manual_control: false,
            idle_timeout_secs: 300,
            color_management: true,
        }
    }

    #[test]
    fn status_value_member_names_and_order() {
        let wallpaper = json!({"enabled": false});
        let value = status_value(&sample(), wallpaper.clone());
        let expected = json!({
            "state": "waiting", "forced": false, "outputs": ["DP-3"], "shown_on": [], "video": "/path",
            "video_hdr": true, "notice": null, "gamepads": 0, "idle_timeout_secs": 300, "color_management": true,
            "manual_control": false, "screensaver_enabled": true, "wallpaper": wallpaper,
        });
        assert_eq!(value, expected);
        let names: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            names,
            [
                "color_management",
                "forced",
                "gamepads",
                "idle_timeout_secs",
                "manual_control",
                "notice",
                "outputs",
                "screensaver_enabled",
                "shown_on",
                "state",
                "video",
                "video_hdr",
                "wallpaper"
            ]
        );
        // The IPC answer: compact, in that order.
        assert_eq!(
            crate::ipc::js_json(&value),
            r#"{"color_management":true,"forced":false,"gamepads":0,"idle_timeout_secs":300,"manual_control":false,"notice":null,"outputs":["DP-3"],"screensaver_enabled":true,"shown_on":[],"state":"waiting","video":"/path","video_hdr":true,"wallpaper":{"enabled":false}}"#
        );
    }

    #[test]
    fn shown_with_a_notice_and_no_video() {
        let facts = ScreensaverFacts {
            state: "shown",
            forced: true,
            shown_on: vec!["DP-3".to_owned(), "HDMI-A-1".to_owned()],
            video: None,
            video_hdr: false,
            notice: Some("No video selected".to_owned()),
            gamepads: 2,
            manual_control: true,
            ..sample()
        };
        let value = status_value(&facts, Value::Null);
        assert_eq!(value["state"], "shown");
        assert_eq!(value["forced"], true);
        assert_eq!(value["shown_on"], json!(["DP-3", "HDMI-A-1"]));
        assert_eq!(value["video"], Value::Null);
        assert_eq!(value["notice"], "No video selected");
        assert_eq!(value["gamepads"], 2);
        assert_eq!(value["manual_control"], true);
    }
}
