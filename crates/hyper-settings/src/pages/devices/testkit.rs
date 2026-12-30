// hyper-shell, no QML counterpart: what the unit tests of the device pages share: HyperWM's monitor replies as the
// compositor writes them (its `j/monitors` format), parsed by the service's model.
//
// Owner: settings-devices.

use hypertk_svc_hyperwm::Monitor;

/// A `j/monitors all` entry of an enabled output at (`x`, `y`) with a 60 Hz mode and a 144 Hz mode of its size and
/// the smaller 1920 × 1080 mode.
pub fn monitor_json(
    name: &str,
    make: &str,
    model: &str,
    width: i32,
    height: i32,
    x: i32,
    y: i32,
) -> String {
    format!(
        r#"{{
    "id": 0, "name": "{name}", "description": "{make} {model} ({name})", "make": "{make}", "model": "{model}",
    "serial": "", "width": {width}, "height": {height}, "physicalWidth": 600, "physicalHeight": 340,
    "refreshRate": 143.97200, "x": {x}, "y": {y},
    "activeWorkspace": {{"address": "1", "id": 1, "type": "normal", "name": "1"}},
    "specialWorkspace": {{"address": "", "type": "", "name": ""}},
    "reserved": [0, 0, 0, 0], "scale": 1.0, "transform": 0, "focused": false, "dpmsStatus": true, "vrr": false,
    "solitary": "0", "solitaryBlockedBy": null, "activelyTearing": false, "tearingBlockedBy": null,
    "directScanoutTo": "0", "directScanoutBlockedBy": null, "disabled": false, "currentFormat": "XRGB8888",
    "mirrorOf": "none",
    "availableModes": ["{width}x{height}@143.97Hz", "{width}x{height}@59.95Hz", "1920x1080@60.00Hz"],
    "colorManagementPreset": "srgb", "sdrBrightness": 1, "sdrSaturation": 1, "sdrMinLuminance": 0.2,
    "sdrMaxLuminance": 80, "hardwareCursorsInUse": true,
    "hardwareDetails": {{"backend": "drm", "hdr": true, "chroma": true, "bt2020": true, "vrrCapable": true}}
}}"#
    )
}

/// A `j/monitors all` reply of enabled outputs `(name, width, height, x, y)`, with ids 0, 1, ….
pub fn monitors_reply(outputs: &[(&str, i32, i32, i32, i32)]) -> String {
    let entries: Vec<String> = outputs
        .iter()
        .enumerate()
        .map(|(id, (name, width, height, x, y))| {
            monitor_json(name, "Acme", "Wide", *width, *height, *x, *y).replacen(
                "\"id\": 0",
                &format!("\"id\": {id}"),
                1,
            )
        })
        .collect();
    format!("[{}]", entries.join(","))
}

/// The parsed monitor of [`monitor_json`].
pub fn monitor(
    name: &str,
    make: &str,
    model: &str,
    width: i32,
    height: i32,
    x: i32,
    y: i32,
) -> Monitor {
    serde_json::from_str(&monitor_json(name, make, model, width, height, x, y))
        .expect("the canned monitor parses")
}

/// Fake system services on a private bus, written from the interface descriptions of UPower
/// (`org.freedesktop.UPower`, `org.freedesktop.UPower.Device`) and power-profiles-daemon
/// (`org.freedesktop.UPower.PowerProfiles`), and bounded waits on the test thread's event loop.
pub(crate) mod fakes {
    use std::collections::HashMap;
    use std::future::Future;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use hypertk::core::EventLoop;
    use hypertk_dbus::testing::PrivateBus;
    use hypertk_dbus::zvariant::{OwnedObjectPath, Value};

    /// The calls a fake service received, as text, in order (fakes run on zbus's threads).
    #[derive(Clone, Default)]
    pub struct CallLog(Arc<Mutex<Vec<String>>>);

    impl CallLog {
        pub fn push(&self, call: impl Into<String>) {
            self.0.lock().unwrap().push(call.into());
        }

        pub fn all(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
    }

    /// Runs `future` on the loop, failing after 20 s.
    pub fn run<F: Future>(event_loop: &EventLoop, future: F) -> F::Output {
        let bounded = futures_lite::future::or(async { Some(future.await) }, async {
            hypertk::core::sleep(Duration::from_secs(20)).await;
            None
        });
        event_loop
            .block_on(bounded)
            .expect("the loop runs")
            .expect("the test timed out")
    }

    /// Waits until `done` holds (the surrounding `run` bounds the wait).
    pub async fn until(done: impl Fn() -> bool) {
        while !done() {
            hypertk::core::sleep(Duration::from_millis(5)).await;
        }
    }

    /// What a fake UPower device reports.
    #[derive(Clone, Debug)]
    pub struct DeviceData {
        pub state: u32,
        pub percentage: f64,
        pub time_to_empty: i64,
        pub time_to_full: i64,
        pub present: bool,
        /// `Capacity`: what the full battery holds against its design, in percent.
        pub capacity: f64,
        /// `ChargeThresholdSupported`.
        pub limit_supported: bool,
        /// `ChargeThresholdEnabled`.
        pub limit_enabled: bool,
        /// `ChargeEndThreshold`.
        pub limit_end: u32,
        /// Whether `EnableChargeThreshold` is refused (polkit's answer to a user without the right).
        pub refuse_limit: bool,
    }

    struct Device(Arc<Mutex<DeviceData>>, CallLog);

    #[zbus::interface(name = "org.freedesktop.UPower.Device")]
    impl Device {
        #[zbus(property)]
        fn native_path(&self) -> String {
            "BAT0".to_owned()
        }
        #[zbus(property, name = "Type")]
        fn kind(&self) -> u32 {
            2
        }
        #[zbus(property)]
        fn state(&self) -> u32 {
            self.0.lock().unwrap().state
        }
        #[zbus(property)]
        fn percentage(&self) -> f64 {
            self.0.lock().unwrap().percentage
        }
        #[zbus(property)]
        fn time_to_empty(&self) -> i64 {
            self.0.lock().unwrap().time_to_empty
        }
        #[zbus(property)]
        fn time_to_full(&self) -> i64 {
            self.0.lock().unwrap().time_to_full
        }
        #[zbus(property)]
        fn icon_name(&self) -> String {
            "battery-good-symbolic".to_owned()
        }
        #[zbus(property)]
        fn is_present(&self) -> bool {
            self.0.lock().unwrap().present
        }
        #[zbus(property)]
        fn is_rechargeable(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn power_supply(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn energy(&self) -> f64 {
            28.5
        }
        #[zbus(property)]
        fn energy_full(&self) -> f64 {
            50.0
        }
        #[zbus(property)]
        fn energy_rate(&self) -> f64 {
            12.25
        }
        #[zbus(property)]
        fn warning_level(&self) -> u32 {
            1
        }
        #[zbus(property)]
        fn vendor(&self) -> String {
            "Acme".to_owned()
        }
        #[zbus(property)]
        fn model(&self) -> String {
            "B-1".to_owned()
        }
        #[zbus(property)]
        fn capacity(&self) -> f64 {
            self.0.lock().unwrap().capacity
        }
        #[zbus(property)]
        fn charge_threshold_supported(&self) -> bool {
            self.0.lock().unwrap().limit_supported
        }
        #[zbus(property)]
        fn charge_threshold_enabled(&self) -> bool {
            self.0.lock().unwrap().limit_enabled
        }
        #[zbus(property)]
        fn charge_end_threshold(&self) -> u32 {
            self.0.lock().unwrap().limit_end
        }

        /// `EnableChargeThreshold` (UPower's own method of a battery).
        #[zbus(name = "EnableChargeThreshold")]
        async fn enable_charge_threshold(
            &self,
            enable: bool,
            #[zbus(signal_emitter)] emitter: zbus::object_server::SignalEmitter<'_>,
        ) -> zbus::fdo::Result<()> {
            if self.0.lock().unwrap().refuse_limit {
                return Err(zbus::fdo::Error::AccessDenied("Not authorized".to_owned()));
            }
            self.1.push(format!("EnableChargeThreshold({enable})"));
            self.0.lock().unwrap().limit_enabled = enable;
            self.charge_threshold_enabled_changed(&emitter).await?;
            Ok(())
        }
    }

    const DISPLAY: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
    /// The battery's own object, as UPower names it.
    const BATTERY: &str = "/org/freedesktop/UPower/devices/battery_BAT0";

    struct Daemon(Arc<Mutex<DeviceData>>);

    #[zbus::interface(name = "org.freedesktop.UPower")]
    impl Daemon {
        #[zbus(name = "EnumerateDevices")]
        fn enumerate_devices(&self) -> Vec<OwnedObjectPath> {
            if self.0.lock().unwrap().present {
                vec![OwnedObjectPath::try_from(BATTERY).unwrap()]
            } else {
                Vec::new()
            }
        }

        #[zbus(name = "GetDisplayDevice")]
        fn get_display_device(&self) -> OwnedObjectPath {
            OwnedObjectPath::try_from(DISPLAY).unwrap()
        }

        #[zbus(property)]
        fn on_battery(&self) -> bool {
            true
        }
    }

    /// A fake UPower with the display device and, while a battery is present, the battery itself.
    pub struct FakeUPower {
        _connection: zbus::blocking::Connection,
        /// The display device's and the battery's state.
        #[allow(
            dead_code,
            reason = "tests change it through the bus when they need to"
        )]
        pub device: Arc<Mutex<DeviceData>>,
        /// What the battery was asked (`EnableChargeThreshold(true)`).
        pub log: CallLog,
    }

    impl FakeUPower {
        /// Announces that the battery's `ChargeThresholdEnabled` changed (a change made by another program).
        pub fn notify_limit_changed(&self) {
            let connection = self._connection.inner();
            zbus::block_on(async {
                let emitter = zbus::object_server::SignalEmitter::new(connection, BATTERY)
                    .expect("an emitter for the battery");
                let interface = connection
                    .object_server()
                    .interface::<_, Device>(BATTERY)
                    .await
                    .expect("the battery's interface");
                interface
                    .get()
                    .await
                    .charge_threshold_enabled_changed(&emitter)
                    .await
                    .expect("the signal");
            });
        }

        /// Serves UPower on the private bus with a battery at `percentage`, discharging, of 91 % capacity, whose
        /// charge can be limited (it is not, now; UPower's end threshold is 80 %).
        pub fn start(bus: &PrivateBus, present: bool, percentage: f64) -> FakeUPower {
            let device = Arc::new(Mutex::new(DeviceData {
                state: 2,
                percentage,
                time_to_empty: 4320,
                time_to_full: 0,
                present,
                capacity: 91.0,
                limit_supported: true,
                limit_enabled: false,
                limit_end: 80,
                refuse_limit: false,
            }));
            let log = CallLog::default();
            let connection = zbus::blocking::connection::Builder::address(bus.address())
                .unwrap()
                .serve_at("/org/freedesktop/UPower", Daemon(device.clone()))
                .unwrap()
                .serve_at(DISPLAY, Device(device.clone(), log.clone()))
                .unwrap()
                .serve_at(BATTERY, Device(device.clone(), log.clone()))
                .unwrap()
                .name("org.freedesktop.UPower")
                .unwrap()
                .build()
                .unwrap();
            FakeUPower {
                _connection: connection,
                device,
                log,
            }
        }
    }

    struct Profiles {
        active: Arc<Mutex<String>>,
        offered: Vec<&'static str>,
        degraded: String,
        log: CallLog,
        /// Whether setting the active profile is refused (polkit's answer to a user without the right).
        refuse: bool,
    }

    #[zbus::interface(name = "org.freedesktop.UPower.PowerProfiles")]
    impl Profiles {
        #[zbus(property)]
        fn active_profile(&self) -> String {
            self.active.lock().unwrap().clone()
        }

        #[zbus(property)]
        fn set_active_profile(&mut self, value: String) -> zbus::fdo::Result<()> {
            if self.refuse {
                return Err(zbus::fdo::Error::AccessDenied("Not authorized".to_owned()));
            }
            self.log.push(format!("ActiveProfile={value}"));
            *self.active.lock().unwrap() = value;
            Ok(())
        }

        #[zbus(property)]
        fn profiles(&self) -> Vec<HashMap<String, Value<'static>>> {
            self.offered
                .iter()
                .map(|profile| {
                    HashMap::from([
                        ("Profile".to_owned(), Value::from((*profile).to_owned())),
                        ("Driver".to_owned(), Value::from("placeholder".to_owned())),
                    ])
                })
                .collect()
        }

        #[zbus(property)]
        fn performance_degraded(&self) -> String {
            self.degraded.clone()
        }

        #[zbus(property)]
        fn actions(&self) -> Vec<String> {
            Vec::new()
        }
    }

    /// A fake power-profiles-daemon.
    pub struct FakeProfiles {
        _connection: zbus::blocking::Connection,
        /// The active profile.
        #[allow(dead_code, reason = "tests read it when they need to")]
        pub active: Arc<Mutex<String>>,
        /// What it was asked.
        pub log: CallLog,
    }

    impl FakeProfiles {
        /// Serves the daemon offering `offered`, with `active` active and `degraded` as the degradation reason.
        pub fn start(
            bus: &PrivateBus,
            offered: &[&'static str],
            active: &str,
            degraded: &str,
        ) -> FakeProfiles {
            FakeProfiles::serve(bus, offered, active, degraded, false)
        }

        /// Serves the daemon, which refuses every request to change the profile.
        pub fn start_refusing(
            bus: &PrivateBus,
            offered: &[&'static str],
            active: &str,
        ) -> FakeProfiles {
            FakeProfiles::serve(bus, offered, active, "", true)
        }

        fn serve(
            bus: &PrivateBus,
            offered: &[&'static str],
            active: &str,
            degraded: &str,
            refuse: bool,
        ) -> FakeProfiles {
            let active = Arc::new(Mutex::new(active.to_owned()));
            let log = CallLog::default();
            let connection = zbus::blocking::connection::Builder::address(bus.address())
                .unwrap()
                .serve_at(
                    "/org/freedesktop/UPower/PowerProfiles",
                    Profiles {
                        active: active.clone(),
                        offered: offered.to_vec(),
                        degraded: degraded.to_owned(),
                        log: log.clone(),
                        refuse,
                    },
                )
                .unwrap()
                .name("org.freedesktop.UPower.PowerProfiles")
                .unwrap()
                .build()
                .unwrap();
            FakeProfiles {
                _connection: connection,
                active,
                log,
            }
        }
    }
}

/// A page context over a fake HyperWM (`testing::FakeHyperwm`) and the thread's event loop: the compositor helper
/// connects to the fake and writes land in the store only (HyperWM reads its files itself; nothing is sent). The store
/// is in memory (HyperWM's lists too: monitor rules, device entries).
pub(crate) struct Harness {
    /// The page context.
    pub context: std::rc::Rc<crate::page::PageContext>,
    /// The compositor.
    pub fake: crate::testing::FakeHyperwm,
    /// The loop the helper's futures run on.
    pub event_loop: hypertk::core::EventLoop,
    /// A headless window the page's items can be put in (and tapped), when the harness was made with one.
    pub window: Option<hypertk::testing::HeadlessWindow>,
    /// The window's clock in milliseconds.
    clock: std::cell::Cell<u64>,
}

impl Harness {
    /// A harness on the in-memory store whose fake answers the canned replies `canned` (`(request, reply)`) from the
    /// first request on.
    pub fn new(tag: &str, canned: &[(&str, &str)]) -> Harness {
        Harness::on(tag, canned)
    }

    /// A harness like [`Harness::new`] for the writes of HyperWM's lists (monitor rules, device entries), which the
    /// in-memory store keeps too; always `Some` (the name and type are the earlier harness's, kept for its tests).
    pub fn with_dconf(tag: &str, canned: &[(&str, &str)]) -> Option<Harness> {
        Some(Harness::on(tag, canned))
    }

    fn on(tag: &str, canned: &[(&str, &str)]) -> Harness {
        let fake = crate::testing::FakeHyperwm::start();
        for (request, reply) in canned {
            fake.reply(request, reply);
        }
        let event_loop = hypertk::core::EventLoop::new().expect("an event loop");
        let dir = crate::testing::tmp_dir(tag);
        let mut config = crate::services::ServiceConfig::headless(&dir);
        config.hyperwm = Some(fake.paths.clone());
        let services = crate::services::Services::new(config, Some(event_loop.clone()));
        let store = crate::testing::gnome_store();
        let context = crate::testing::context_on(store, services);
        let harness = Harness {
            context,
            fake,
            event_loop,
            window: None,
            clock: std::cell::Cell::new(0),
        };
        harness.dispatch_until(|| harness.context.compositor.connected().get_untracked());
        harness
    }

    /// A harness like [`Harness::new`] with a headless window of `width` by `height` dp that holds the overlay (menus
    /// and dialogs open in it).
    pub fn with_window(tag: &str, canned: &[(&str, &str)], width: f32, height: f32) -> Harness {
        Harness::new(tag, canned).windowed(width, height)
    }

    /// A harness like [`Harness::with_window`] on a private dconf ([`Harness::with_dconf`]).
    pub fn with_window_dconf(
        tag: &str,
        canned: &[(&str, &str)],
        width: f32,
        height: f32,
    ) -> Option<Harness> {
        Some(Harness::with_dconf(tag, canned)?.windowed(width, height))
    }

    /// The harness with a headless window of `width` by `height` dp that holds the overlay.
    fn windowed(self, width: f32, height: f32) -> Harness {
        let mut harness = self;
        let window =
            hypertk::testing::HeadlessWindow::new(hypertk::core::geom::Size::new(width, height));
        let overlay = harness.context.overlay.item().clone();
        window.content_item().add_child(&overlay);
        overlay.anchors().fill(Some(&window.content_item()));
        harness.window = Some(window);
        harness
    }

    /// `spec` built as the window shows a page: its view fills the harness's window (made with one), below the overlay.
    pub fn mount(
        &self,
        spec: &crate::page::PageSpec,
    ) -> std::rc::Rc<crate::frame::page_view::PageView> {
        let view = crate::frame::page_view::PageView::new(&self.context, spec);
        let content = self.window().content_item();
        content.add_child(view.item());
        view.item().anchors().fill(Some(&content));
        self.frame(50);
        view
    }

    /// A tap on a named part of a row's control, the row scrolled into view first.
    pub fn tap_part(&self, view: &crate::frame::page_view::PageView, row: &str, part: &str) {
        self.frame(100);
        view.reveal(row, false);
        self.frame(100);
        let item = view
            .row(row)
            .unwrap_or_else(|| panic!("no row {row}"))
            .control()
            .unwrap_or_else(|| panic!("{row} has no control"))
            .parts()
            .into_iter()
            .find(|(name, _)| *name == part)
            .unwrap_or_else(|| panic!("{row} has no part {part}"))
            .1;
        hypertk::settle();
        self.tap(&item);
    }

    /// The window of a harness made with one.
    pub fn window(&self) -> &hypertk::testing::HeadlessWindow {
        self.window.as_ref().expect("a harness with a window")
    }

    /// Lays out and draws a frame `millis` after the last one the window was given.
    pub fn frame(&self, millis: u64) {
        self.clock.set(self.clock.get() + millis);
        self.window()
            .frame(std::time::Duration::from_millis(self.clock.get()));
    }

    /// A press and release of the primary button in the middle of `item` (window coordinates), then a frame.
    pub fn tap(&self, item: &hypertk::Item) {
        let rect = item.window_bounds();
        self.tap_at(hypertk::core::geom::Point::new(
            rect.x + rect.width / 2.0,
            rect.y + rect.height / 2.0,
        ));
    }

    /// A press and release at a point of the window, then a frame.
    pub fn tap_at(&self, at: hypertk::core::geom::Point) {
        use hypertk::input::{DeviceClass, MotionAction};
        let at_ms = |extra: u64| std::time::Duration::from_millis(self.clock.get() + extra);
        self.window()
            .motion(MotionAction::Down, DeviceClass::Mouse, at, at_ms(10));
        self.window()
            .motion(MotionAction::Up, DeviceClass::Mouse, at, at_ms(50));
        self.frame(100);
    }

    /// A key press with modifiers (xkb bits) and the text it types, then a frame.
    pub fn key(&self, keysym: hypertk::input::Keysym, mods: u32, text: Option<&str>) {
        self.clock.set(self.clock.get() + 20);
        self.window().press_key(
            keysym,
            mods,
            text,
            std::time::Duration::from_millis(self.clock.get()),
        );
        self.frame(16);
    }

    /// Replaces the text of the field `field` (a tap focuses it, Ctrl+A selects what it shows) with `text` and
    /// presses Return.
    pub fn type_into(&self, field: &hypertk::Item, text: &str) {
        use hypertk::input::Keysym;
        /// The xkb Control bit.
        const CONTROL: u32 = 1 << 2;
        self.tap(field);
        self.key(Keysym::from_char('a'), CONTROL, None);
        for c in text.chars() {
            self.key(Keysym::from_char(c), 0, Some(&c.to_string()));
        }
        self.key(Keysym::RETURN, 0, None);
    }

    /// Iterates the loop until `done` holds, failing after 20 s.
    pub fn dispatch_until(&self, done: impl Fn() -> bool) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !done() {
            assert!(std::time::Instant::now() < end, "the test timed out");
            self.event_loop
                .dispatch(Some(std::time::Duration::from_millis(10)))
                .expect("the loop runs");
        }
    }

    /// Iterates the loop for `duration`.
    pub fn dispatch_for(&self, duration: std::time::Duration) {
        let end = std::time::Instant::now() + duration;
        while std::time::Instant::now() < end {
            self.event_loop
                .dispatch(Some(std::time::Duration::from_millis(10)))
                .expect("the loop runs");
        }
    }

    /// The requests the fake got other than reads (`j/…`), in order: a settings write causes none.
    pub fn commands(&self) -> Vec<String> {
        self.fake
            .requests()
            .into_iter()
            .filter(|request| !request.starts_with("j/"))
            .collect()
    }

    /// Runs the loop for a moment and asserts that the fake got no request other than reads.
    pub fn assert_nothing_sent(&self) {
        self.dispatch_for(std::time::Duration::from_millis(200));
        assert_eq!(
            self.commands(),
            Vec::<String>::new(),
            "HyperWM reads dconf itself"
        );
    }

    /// The stored monitor rule of an output.
    pub fn rule(&self, output: &str) -> Option<crate::compositor::MonitorRule> {
        self.context
            .compositor
            .monitor_rules()
            .get_untracked()
            .into_iter()
            .find(|rule| rule.output == output)
    }

    /// Waits until the stored rule of an output satisfies `done`; the rule.
    pub fn wait_for_rule(
        &self,
        output: &str,
        done: impl Fn(&crate::compositor::MonitorRule) -> bool,
    ) -> crate::compositor::MonitorRule {
        self.dispatch_until(|| self.rule(output).is_some_and(|rule| done(&rule)));
        self.rule(output).expect("the rule")
    }

    /// Waits until a change of an output is previewed with a rule that satisfies `done` and the fake HyperWM got its
    /// `keyword monitor <rule>`; the rule. A preview stores nothing.
    pub fn wait_for_preview(
        &self,
        output: &str,
        done: impl Fn(&crate::compositor::MonitorRule) -> bool,
    ) -> crate::compositor::MonitorRule {
        let previewed = || {
            self.context
                .compositor
                .previewed_rule(output)
                .filter(|rule| done(rule))
        };
        self.dispatch_until(|| {
            previewed().is_some_and(|rule| {
                self.fake
                    .requests()
                    .contains(&format!("keyword monitor {}", rule.keyword_text()))
            })
        });
        previewed().expect("the preview")
    }

    /// Waits until the fake HyperWM got `request`.
    pub fn wait_for_request(&self, request: &str) {
        self.dispatch_until(|| self.fake.requests().iter().any(|sent| sent == request));
    }
}

/// A page context on `store` whose navigator records what it is asked to open, with the list of those targets.
pub(crate) fn context_with_navigator(
    store: std::rc::Rc<crate::data::Store>,
    tag: &str,
) -> (
    std::rc::Rc<crate::page::PageContext>,
    std::rc::Rc<std::cell::RefCell<Vec<String>>>,
) {
    let dir = crate::testing::tmp_dir(tag);
    let services =
        crate::services::Services::new(crate::services::ServiceConfig::headless(&dir), None);
    let context = crate::testing::context_on(store, services);
    let context = std::rc::Rc::try_unwrap(context)
        .unwrap_or_else(|_| panic!("a fresh context has no other holder"));
    let opened: std::rc::Rc<std::cell::RefCell<Vec<String>>> = std::rc::Rc::default();
    let navigator = {
        let opened = opened.clone();
        crate::page::Navigator::new(std::rc::Rc::new(move |target: &str| {
            opened.borrow_mut().push(target.to_owned());
        }))
    };
    (
        std::rc::Rc::new(crate::page::PageContext {
            navigator,
            ..context
        }),
        opened,
    )
}

/// `spec` mounted on a headless window of 1100 by 900 dp over `context`, and the window.
pub(crate) fn mount_in_window(
    context: &std::rc::Rc<crate::page::PageContext>,
    spec: &crate::page::PageSpec,
) -> (
    hypertk::testing::HeadlessWindow,
    std::rc::Rc<crate::frame::page_view::PageView>,
) {
    let window =
        hypertk::testing::HeadlessWindow::new(hypertk::core::geom::Size::new(1100.0, 900.0));
    let overlay = context.overlay.item().clone();
    window.content_item().add_child(&overlay);
    overlay.anchors().fill(Some(&window.content_item()));
    let view = crate::frame::page_view::PageView::new(context, spec);
    window.content_item().add_child(view.item());
    view.item().anchors().fill(Some(&window.content_item()));
    window.frame(std::time::Duration::from_millis(100));
    (window, view)
}

/// A press and release of the primary button in the middle of the item, then a frame.
pub(crate) fn tap_in_window(window: &hypertk::testing::HeadlessWindow, item: &hypertk::Item) {
    use hypertk::input::{DeviceClass, MotionAction};
    hypertk::settle();
    let rect = item.window_bounds();
    let at = hypertk::core::geom::Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    window.motion(
        MotionAction::Down,
        DeviceClass::Mouse,
        at,
        std::time::Duration::from_millis(200),
    );
    window.motion(
        MotionAction::Up,
        DeviceClass::Mouse,
        at,
        std::time::Duration::from_millis(240),
    );
    window.frame(std::time::Duration::from_millis(300));
}
