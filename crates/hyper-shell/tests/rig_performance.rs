// hyper-shell, no QML counterpart: performance numbers of the shell in the rig (fleet-3 integration): the CPU time and
// wake-ups while idle (no polling is expected: about zero), the memory after the start and after a long loop of
// opening and closing modules, the frame pacing and the CPU time per frame of the shade, all apps, recents and the
// on-screen keyboard opening and closing, and the CPU and GPU use of the video wallpaper playing a 1080p video.
//
// Numbers come from the kernel (`/proc/<pid>/stat`, `status`, `smaps_rollup`, the threads' context switches), from the
// shell's own Wayland trace (`WAYLAND_DEBUG=1`: the time of every `wl_surface.commit`) and from `nvidia-smi
// --query-gpu` (the whole GPU) when it is installed; the test prints them and writes them to `CARGO_TARGET_TMPDIR/performance/report.txt`. It
// asserts only what the design promises: an idle shell uses (almost) no CPU and does not wake up periodically.
//
// Run (a release build gives representative numbers): HYPERTK_RIG_HYPRLAND=<Hyprland> HYPERTK_TEST_REAL_GPU=1 cargo
// xtask rig run --instance <slug> -- cargo test --offline --release -p hyper-shell --test rig_performance -- --ignored
// --nocapture. `HYPERTK_PERF_CYCLES` sets the loop's length (default 120 cycles of six modules; the memory is
// reported every 60 cycles). `HYPERTK_PERF_PER_MODULE=1` adds the memory each module keeps when it opens and
// closes alone, and skips the trace and the video.

mod common;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hypertk::gvariant::ToVariant;

/// `/proc/<pid>/stat`'s times are in USER_HZ ticks, 100 per second on Linux (the ABI fixes it).
const TICKS_PER_SECOND: f64 = 100.0;

/// The settings every run starts with: the idle policy and the screensaver off, so that nothing dims, blanks or plays
/// while the numbers are taken.
fn quiet_settings(dir: &Path) {
    let client = common::dconf_client(dir);
    for key in [
        "/org/hyperde/shell/idle/enabled",
        "/org/hyperde/shell/screensaver/enabled",
    ] {
        client
            .write(key, Some(false.to_variant()))
            .expect("a write");
    }
    let _ = client.sync();
}

/// The CPU time of a process so far (user and system), in seconds.
fn cpu_seconds(pid: u32) -> f64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).expect("the process's stat");
    // The fields after the command's closing parenthesis start with the state (field 3); utime and stime are 14, 15.
    let rest = &stat[stat.rfind(')').expect("the command") + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let ticks: f64 = fields[11].parse::<f64>().unwrap() + fields[12].parse::<f64>().unwrap();
    ticks / TICKS_PER_SECOND
}

/// The context switches of all the process's threads so far (each is a wake-up or a preemption).
fn context_switches(pid: u32) -> u64 {
    let mut total = 0;
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
        return 0;
    };
    for task in tasks.flatten() {
        let Ok(status) = std::fs::read_to_string(task.path().join("status")) else {
            continue;
        };
        for line in status.lines() {
            if let Some(value) = line
                .strip_prefix("voluntary_ctxt_switches:")
                .or_else(|| line.strip_prefix("nonvoluntary_ctxt_switches:"))
            {
                total += value.trim().parse::<u64>().unwrap_or(0);
            }
        }
    }
    total
}

/// The context switches of each of the process's threads so far, by thread name (`comm`).
fn context_switches_by_thread(pid: u32) -> HashMap<String, u64> {
    let mut out: HashMap<String, u64> = HashMap::new();
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
        return out;
    };
    for task in tasks.flatten() {
        let name = std::fs::read_to_string(task.path().join("comm"))
            .unwrap_or_default()
            .trim()
            .to_owned();
        let Ok(status) = std::fs::read_to_string(task.path().join("status")) else {
            continue;
        };
        let switches: u64 = status
            .lines()
            .filter_map(|line| {
                line.strip_prefix("voluntary_ctxt_switches:")
                    .or_else(|| line.strip_prefix("nonvoluntary_ctxt_switches:"))
            })
            .map(|value| value.trim().parse::<u64>().unwrap_or(0))
            .sum();
        *out.entry(name).or_default() += switches;
    }
    out
}

/// A `kB` field of a `/proc` file, in MiB.
fn proc_mib(pid: u32, file: &str, field: &str) -> f64 {
    std::fs::read_to_string(format!("/proc/{pid}/{file}"))
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                line.strip_prefix(field).and_then(|rest| {
                    rest.trim()
                        .trim_end_matches("kB")
                        .trim()
                        .parse::<f64>()
                        .ok()
                })
            })
        })
        .map_or(0.0, |kib| kib / 1024.0)
}

/// The resident memory (RSS, its anonymous part and PSS) and the thread count.
fn memory(pid: u32) -> String {
    let threads = std::fs::read_dir(format!("/proc/{pid}/task")).map_or(0, |tasks| tasks.count());
    format!(
        "RSS {:.1} MiB (anonymous {:.1} MiB), PSS {:.1} MiB, {threads} threads",
        proc_mib(pid, "status", "VmRSS:"),
        proc_mib(pid, "status", "RssAnon:"),
        proc_mib(pid, "smaps_rollup", "Pss:"),
    )
}

/// The wall clock as seconds of the day (UTC), the time base of the Wayland trace's `[HH:MM:SS.uuuuuu]` stamps.
fn day_seconds() -> f64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    (now.as_secs() % 86_400) as f64 + f64::from(now.subsec_micros()) / 1e6
}

/// One `wl_surface.commit` request of the trace: its time (seconds of the day) and the surface's id.
fn commits(log: &Path) -> Vec<(f64, u32)> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix('[') else {
            continue;
        };
        let Some((stamp, request)) = rest.split_once(']') else {
            continue;
        };
        // `[stamp] {Queue name}  -> wl_surface#N.commit()`: the queue's name is optional.
        let request = request.trim_start();
        let request = match request.strip_prefix('{') {
            Some(rest) => rest.split_once('}').map_or(rest, |(_, after)| after),
            None => request,
        };
        let Some(surface) = request
            .trim_start()
            .strip_prefix("-> wl_surface#")
            .and_then(|r| r.strip_suffix(".commit()"))
        else {
            continue;
        };
        let parts: Vec<&str> = stamp.split(':').collect();
        if parts.len() != 3 {
            continue;
        }
        let (Ok(h), Ok(m), Ok(s)) = (
            parts[0].parse::<f64>(),
            parts[1].parse::<f64>(),
            parts[2].parse::<f64>(),
        ) else {
            continue;
        };
        if let Ok(id) = surface.parse::<u32>() {
            out.push((h * 3600.0 + m * 60.0 + s, id));
        }
    }
    out
}

/// A module that opens and closes: its IPC calls.
struct Animation {
    name: &'static str,
    open: Vec<String>,
    close: Vec<String>,
}

fn animations(output: &str) -> Vec<Animation> {
    let v = |args: &[&str]| args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
    vec![
        Animation {
            name: "shade (quick settings)",
            open: v(&["shade", "openOn", output, "quickSettings"]),
            close: v(&["shade", "close"]),
        },
        Animation {
            name: "all apps",
            open: v(&["appdrawer", "toggle", output]),
            close: v(&["appdrawer", "toggle", output]),
        },
        Animation {
            name: "recents",
            open: v(&["shell", "recents"]),
            close: v(&["recents", "key", "escape"]),
        },
        Animation {
            name: "on-screen keyboard",
            open: v(&["keyboard", "fake", output, "normal"]),
            close: v(&["keyboard", "hide"]),
        },
    ]
}

fn ipc(args: &[String]) -> String {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (code, answer) = common::ipc(&args);
    assert_eq!(code, 0, "ipc {args:?}: {answer}");
    answer
}

/// Opens and closes an animation `cycles` times with `hold` after each call; returns the windows of time (seconds of
/// the day) from each call to the next.
fn cycle(animation: &Animation, cycles: usize, hold: Duration) -> Vec<(f64, f64)> {
    let mut windows = Vec::new();
    for _ in 0..cycles {
        for call in [&animation.open, &animation.close] {
            let start = day_seconds();
            ipc(call);
            sleep(hold);
            windows.push((start, day_seconds()));
        }
    }
    windows
}

/// Frame pacing within `windows`: the commits of the surface that committed most, their count and the intervals
/// between consecutive commits within one window (median, 95th percentile, maximum), in ms.
fn pacing(all: &[(f64, u32)], windows: &[(f64, f64)]) -> (usize, f64, f64, f64) {
    let inside = |t: f64| windows.iter().any(|(a, b)| t >= *a && t <= *b);
    let mut by_surface: HashMap<u32, usize> = HashMap::new();
    for (t, id) in all {
        if inside(*t) {
            *by_surface.entry(*id).or_default() += 1;
        }
    }
    let Some((&busiest, _)) = by_surface.iter().max_by_key(|(_, count)| **count) else {
        return (0, 0.0, 0.0, 0.0);
    };
    let total: usize = by_surface.values().sum();
    let mut intervals = Vec::new();
    for (a, b) in windows {
        let times: Vec<f64> = all
            .iter()
            .filter(|(t, id)| *id == busiest && t >= a && t <= b)
            .map(|(t, _)| *t)
            .collect();
        intervals.extend(times.windows(2).map(|w| (w[1] - w[0]) * 1000.0));
    }
    if intervals.is_empty() {
        return (total, 0.0, 0.0, 0.0);
    }
    intervals.sort_by(f64::total_cmp);
    let at = |q: f64| intervals[((intervals.len() - 1) as f64 * q).round() as usize];
    (total, at(0.5), at(0.95), *intervals.last().unwrap())
}

/// One sample of the whole GPU's use (`nvidia-smi --query-gpu`: utilization.gpu and utilization.decoder, percent).
/// The whole GPU: the machine's own session draws on it too, so the video's share is the difference against the
/// same shell without the video. (`nvidia-smi pmon`, per process, is not
/// used: it does not run with every driver.)
fn gpu_sample() -> Option<(f64, f64)> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-gpu=utilization.gpu,utilization.decoder",
            "--format=csv,noheader,nounits",
        ])
        .env_clear()
        .envs(std::env::vars_os().filter(|(key, _)| key == "PATH"))
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut fields = text
        .lines()
        .next()?
        .split(',')
        .map(|f| f.trim().parse::<f64>());
    match (fields.next(), fields.next()) {
        (Some(Ok(gpu)), Some(Ok(decoder))) => Some((gpu, decoder)),
        _ => None,
    }
}

/// The process's CPU use (percent of one core) and the GPU's mean use over `seconds`, sampled once a second.
fn cpu_and_gpu(pid: u32, seconds: u32) -> (f64, String) {
    let (cpu0, t0) = (cpu_seconds(pid), Instant::now());
    let mut samples = Vec::new();
    for second in 1..=seconds {
        if let Some(sample) = gpu_sample() {
            samples.push(sample);
        }
        let next = t0 + Duration::from_secs(u64::from(second));
        sleep(next.saturating_duration_since(Instant::now()));
    }
    let elapsed = t0.elapsed().as_secs_f64();
    let cpu = (cpu_seconds(pid) - cpu0) / elapsed * 100.0;
    let gpu = if samples.is_empty() {
        "not measured (nvidia-smi gave no sample)".to_owned()
    } else {
        let n = samples.len() as f64;
        format!(
            "whole GPU {:.1} %, decoder {:.1} % (mean of {} samples)",
            samples.iter().map(|s| s.0).sum::<f64>() / n,
            samples.iter().map(|s| s.1).sum::<f64>() / n,
            samples.len()
        )
    };
    (cpu, gpu)
}

/// A 1080p, 30 fps, 10 s test video made by the system's ffmpeg (testsrc2).
fn encode_1080p(dir: &Path, encoder: &str, name: &str) -> Option<PathBuf> {
    let path = dir.join(name);
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1920x1080:rate=30",
            "-t",
            "10",
        ])
        .args(["-c:v", encoder, "-pix_fmt", "yuv420p"])
        .arg(&path)
        .env_clear()
        .envs(std::env::vars_os().filter(|(key, _)| key == "PATH"))
        .stdin(Stdio::null())
        .status()
        .ok()?;
    status.success().then_some(path)
}

fn first_output() -> String {
    common::monitors()
        .into_iter()
        .next()
        .and_then(|m| m["name"].as_str().map(str::to_owned))
        .expect("a monitor in the rig")
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline --release -p hyper-shell --test rig_performance -- --ignored --nocapture"]
fn performance_in_the_rig() {
    let cycles: usize = std::env::var("HYPERTK_PERF_CYCLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(120);
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("performance");
    std::fs::create_dir_all(&out).expect("the report's directory");
    let mut report = String::new();
    let mut line = |text: String| {
        println!("{text}");
        report.push_str(&text);
        report.push('\n');
    };
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    line(format!("build: {profile}"));
    let output = first_output();
    let modules = "Wallpaper,Notifications,Shade,AppDrawer,Home,Recents,Navigation,Osd,PowerMenu,Lock,Keyboard,Idle,\
                   Screensaver";
    // Tablet mode with touch, so that the on-screen keyboard shows for a focused field (as the keyboard's rig tests).
    let input = r#"{"touch":true,"pointer":true,"keyboard":true,"tabletMode":true}"#;
    let env = [
        ("HYPER_SHELL_MODULES", modules),
        ("HYPER_SHELL_DEV", "1"),
        ("HYPER_SHELL_INPUT", input),
    ];

    // Phase 1: idle, memory, the CPU time of the animations, the loop.
    let dir = common::test_dir("performance");
    let shell = common::start_shell_in(&dir, &env, Duration::from_secs(60));
    quiet_settings(&dir);
    let pid = shell.child.id();
    sleep(Duration::from_secs(5));
    line(format!("memory after the start (5 s): {}", memory(pid)));

    let idle_seconds = 30.0;
    let by_thread0 = context_switches_by_thread(pid);
    let (cpu0, switches0, t0) = (cpu_seconds(pid), context_switches(pid), Instant::now());
    sleep(Duration::from_secs_f64(idle_seconds));
    let (cpu1, switches1) = (cpu_seconds(pid), context_switches(pid));
    let by_thread1 = context_switches_by_thread(pid);
    let elapsed = t0.elapsed().as_secs_f64();
    let idle_cpu = (cpu1 - cpu0) / elapsed * 100.0;
    let idle_wakeups = (switches1 - switches0) as f64 / elapsed;
    line(format!(
        "idle for {elapsed:.0} s: CPU {idle_cpu:.3} % ({:.2} s), {} context switches ({idle_wakeups:.2}/s)",
        cpu1 - cpu0,
        switches1 - switches0
    ));
    let mut threads: Vec<(String, u64)> = by_thread1
        .iter()
        .map(|(name, after)| {
            (
                name.clone(),
                after.saturating_sub(*by_thread0.get(name).unwrap_or(&0)),
            )
        })
        .filter(|(_, n)| *n > 0)
        .collect();
    threads.sort_by_key(|thread| std::cmp::Reverse(thread.1));
    line(format!("idle context switches by thread: {threads:?}"));

    let hold = Duration::from_millis(800);
    let animation_cycles = 10;
    let mut cpu_per_animation = Vec::new();
    for animation in animations(&output) {
        // One open and close first, its answers in the report (they show the module did what was asked).
        let opened = ipc(&animation.open);
        sleep(hold);
        let closed = ipc(&animation.close);
        sleep(hold);
        line(format!(
            "{}: open answers {:?}, close answers {:?}",
            animation.name,
            opened.trim(),
            closed.trim()
        ));
        let before = cpu_seconds(pid);
        cycle(&animation, animation_cycles, hold);
        let spent = cpu_seconds(pid) - before;
        cpu_per_animation.push(spent);
    }
    let _ = common::ipc(&["keyboard", "fake", &output, ""]);

    let start = Instant::now();
    let loop_calls: Vec<(Vec<String>, Vec<String>)> = {
        let mut calls: Vec<(Vec<String>, Vec<String>)> = animations(&output)
            .into_iter()
            .map(|a| (a.open, a.close))
            .collect();
        calls.push((
            vec!["shell".into(), "power".into()],
            vec!["shell".into(), "close".into()],
        ));
        calls.push((
            vec!["osd".into(), "brightnessUp".into()],
            vec!["osd".into(), "brightnessDown".into()],
        ));
        calls
    };
    let mut halfway = String::new();
    for n in 0..cycles {
        for (open, close) in &loop_calls {
            let _ = common::ipc(&open.iter().map(String::as_str).collect::<Vec<_>>());
            sleep(Duration::from_millis(250));
            let _ = common::ipc(&close.iter().map(String::as_str).collect::<Vec<_>>());
            sleep(Duration::from_millis(250));
        }
        if (n + 1) % 60 == 0 && n + 1 < cycles {
            let _ = write!(halfway, "after {} cycles {}; ", n + 1, memory(pid));
        }
    }
    let _ = common::ipc(&["keyboard", "fake", &output, ""]);
    sleep(Duration::from_secs(3));
    line(format!(
        "loop of {cycles} cycles of six modules opened and closed ({:.0} s): {halfway}after {cycles} cycles {}",
        start.elapsed().as_secs_f64(),
        memory(pid)
    ));
    // With `HYPERTK_PERF_PER_MODULE=1`: each module alone, 20 cycles to warm up, then 100 more, and how much the
    // resident memory grew over those 100 (to find which module's open and close keeps memory).
    if std::env::var("HYPERTK_PERF_PER_MODULE").is_ok_and(|v| v == "1") {
        for (open, close) in &loop_calls {
            let run = |n: usize| {
                for _ in 0..n {
                    let _ = common::ipc(&open.iter().map(String::as_str).collect::<Vec<_>>());
                    sleep(Duration::from_millis(250));
                    let _ = common::ipc(&close.iter().map(String::as_str).collect::<Vec<_>>());
                    sleep(Duration::from_millis(250));
                }
            };
            run(20);
            sleep(Duration::from_secs(2));
            let before = proc_mib(pid, "status", "RssAnon:");
            run(100);
            sleep(Duration::from_secs(2));
            let after = proc_mib(pid, "status", "RssAnon:");
            line(format!(
                "{open:?}/{close:?}: 100 cycles alone after 20 to warm up: anonymous RSS {before:.1} -> {after:.1} MiB \
                 ({:+.1} KiB per cycle)",
                (after - before) * 1024.0 / 100.0
            ));
        }
        let _ = common::ipc(&["keyboard", "fake", &output, ""]);
    }
    assert!(shell.log_text().lines().all(|l| !l.contains("panicked")));
    drop(shell);
    if std::env::var("HYPERTK_PERF_PER_MODULE").is_ok_and(|v| v == "1") {
        std::fs::write(out.join("report-per-module.txt"), &report).expect("the report");
        return;
    }

    // Phase 2: frame pacing from the shell's Wayland trace (the trace costs CPU, so phase 1 measured without it).
    let dir = common::test_dir("performance-trace");
    let traced_env = [
        ("HYPER_SHELL_MODULES", modules),
        ("HYPER_SHELL_DEV", "1"),
        ("HYPER_SHELL_INPUT", input),
        ("WAYLAND_DEBUG", "1"),
    ];
    let shell = common::start_shell_in(&dir, &traced_env, Duration::from_secs(60));
    quiet_settings(&dir);
    sleep(Duration::from_secs(5));
    let mut windows_per_animation = Vec::new();
    for animation in animations(&output) {
        windows_per_animation.push(cycle(&animation, animation_cycles, hold));
    }
    let _ = common::ipc(&["keyboard", "fake", &output, ""]);
    let all = commits(&shell.log);
    for ((animation, windows), spent) in animations(&output)
        .iter()
        .zip(&windows_per_animation)
        .zip(&cpu_per_animation)
    {
        let (frames, median, p95, max) = pacing(&all, windows);
        let per_frame = if frames > 0 {
            spent / frames as f64 * 1000.0
        } else {
            0.0
        };
        line(format!(
            "{}: {animation_cycles} open/close cycles: {frames} commits, interval median {median:.1} ms, 95th \
             percentile {p95:.1} ms, max {max:.1} ms; CPU {spent:.2} s, {per_frame:.2} ms per frame",
            animation.name
        ));
    }
    drop(shell);

    // Phase 3: the video wallpaper (1080p30 H.264 and H.265) on the real GPU.
    if std::env::var("HYPERTK_TEST_REAL_GPU").is_ok_and(|v| v == "1") {
        for (encoder, name, codec) in [
            ("libx264", "testsrc2-1080p.h264.mp4", "h264"),
            ("libx265", "testsrc2-1080p.h265.mp4", "hevc"),
        ] {
            // A fresh directory (and so a fresh settings database) per codec: the run before must not leave the
            // wallpaper on.
            let dir = common::test_dir(&format!("performance-video-{codec}"));
            let Some(video) = encode_1080p(&dir, encoder, name) else {
                line(format!(
                    "video wallpaper {codec}: skipped (ffmpeg has no {encoder})"
                ));
                continue;
            };
            let shell = common::start_shell_in(&dir, &env, Duration::from_secs(60));
            quiet_settings(&dir);
            sleep(Duration::from_secs(5));
            let (base_cpu, base_gpu) = cpu_and_gpu(shell.child.id(), 10);
            line(format!(
                "the same shell before the video wallpaper ({codec} run): CPU {base_cpu:.2} %; {base_gpu}"
            ));
            let client = common::dconf_client(&dir);
            client
                .write(
                    "/org/hyperde/shell/wallpaper-video/video",
                    Some(video.display().to_string().to_variant()),
                )
                .expect("a write");
            client
                .write(
                    "/org/hyperde/shell/wallpaper-video/enabled",
                    Some(true.to_variant()),
                )
                .expect("a write");
            let _ = client.sync();
            let deadline = Instant::now() + Duration::from_secs(30);
            let marker = format!("video {}: {codec}", video.display());
            while !shell.log_text().contains(&marker) && Instant::now() < deadline {
                sleep(Duration::from_millis(200));
            }
            let pid = shell.child.id();
            sleep(Duration::from_secs(5));
            let seconds = 20;
            let (cpu, gpu) = cpu_and_gpu(pid, seconds);
            line(format!(
                "video wallpaper, 1080p30 {codec} on every output ({}): CPU {cpu:.2} % over {seconds} s; {gpu}; {}",
                if shell.log_text().contains(&marker) {
                    "playing"
                } else {
                    "the probe did not report it"
                },
                memory(pid)
            ));
        }
    } else {
        line("video wallpaper: skipped (needs HYPERTK_TEST_REAL_GPU=1)".to_owned());
    }

    let mut text = String::new();
    let _ = write!(text, "{report}");
    std::fs::write(out.join("report.txt"), text).expect("the report");

    // What the design promises: no polling while idle.
    assert!(idle_cpu < 1.0, "an idle shell uses {idle_cpu:.3} % CPU");
    assert!(
        idle_wakeups < 20.0,
        "an idle shell wakes {idle_wakeups:.2} times a second"
    );
}
