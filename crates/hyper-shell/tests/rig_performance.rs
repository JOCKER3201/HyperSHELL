// hyper-shell, no QML counterpart: performance numbers of the shell in the rig (fleet-3 integration): the CPU time and
// wake-ups while idle (no polling is expected: about zero), the memory after the start and after a long loop of
// opening and closing modules, the CPU time of the shade, all apps and the on-screen keyboard opening and closing, and
// the CPU and GPU use of the video wallpaper playing a 1080p video. The shell runs inside HyperWM, so the process
// measured is the compositor with the shell in it (its pid from the rig). Frame pacing is not measured: it came from
// the client shell's Wayland trace of its `wl_surface.commit` requests, and the embedded shell has no Wayland
// connection to trace.
//
// Numbers come from the kernel (`/proc/<pid>/stat`, `status`, `smaps_rollup`, the threads' context switches) and from
// `nvidia-smi --query-gpu` (the whole GPU) when it is installed; the test prints them and writes them to
// `CARGO_TARGET_TMPDIR/performance/report.txt`. It asserts only what the design promises: an idle shell uses (almost)
// no CPU and does not wake up periodically.
//
// Run (a release build gives representative numbers): HYPERTK_TEST_REAL_GPU=1 cargo test --offline --release -p
// hyper-shell --test rig_performance -- --ignored --nocapture, with HYPERTK_RIG_HYPERCTL set. `HYPERTK_PERF_CYCLES`
// sets the loop's length (default 120 cycles of five modules; the memory is reported every 60 cycles). `HYPERTK_PERF_PER_MODULE=1` adds the memory each module keeps when it opens and
// closes alone, and skips the video.

mod common;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use hypertk::gvariant::ToVariant;

/// `/proc/<pid>/stat`'s times are in USER_HZ ticks, 100 per second on Linux (the ABI fixes it).
const TICKS_PER_SECOND: f64 = 100.0;

/// The settings every run starts with: the idle policy and the screensaver off, so that nothing dims, blanks or plays
/// while the numbers are taken.
fn quiet_settings(dir: &Path) {
    common::set_shell_settings(
        dir,
        &[
            ("idle.enabled", false.to_variant()),
            ("screensaver.enabled", false.to_variant()),
        ],
    );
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

/// Opens and closes an animation `cycles` times with `hold` after each call.
fn cycle(animation: &Animation, cycles: usize, hold: Duration) {
    for _ in 0..cycles {
        for call in [&animation.open, &animation.close] {
            ipc(call);
            sleep(hold);
        }
    }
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
#[ignore = "needs the rig programs: cargo test --offline --release -p hyper-shell --test rig_performance -- --ignored --nocapture with HYPERTK_RIG_HYPERCTL set"]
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
    let modules =
        "Wallpaper,Notifications,Shade,AppDrawer,Home,Osd,PowerMenu,Lock,Keyboard,Idle,Screensaver";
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
    let output = first_output();
    quiet_settings(&dir);
    let pid = shell.pid();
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
        line(format!(
            "{}: {animation_cycles} open/close cycles: CPU {spent:.2} s",
            animation.name
        ));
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
        "loop of {cycles} cycles of five modules opened and closed ({:.0} s): {halfway}after {cycles} cycles {}",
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

    // Phase 2: the video wallpaper (1080p30 H.264 and H.265) on the real GPU.
    if std::env::var("HYPERTK_TEST_REAL_GPU").is_ok_and(|v| v == "1") {
        for (encoder, name, codec) in [
            ("libx264", "testsrc2-1080p.h264.mp4", "h264"),
            ("libx265", "testsrc2-1080p.h265.mp4", "hevc"),
        ] {
            // A fresh directory (and so fresh settings files) per codec: the run before must not leave the wallpaper
            // on.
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
            let (base_cpu, base_gpu) = cpu_and_gpu(shell.pid(), 10);
            line(format!(
                "the same shell before the video wallpaper ({codec} run): CPU {base_cpu:.2} %; {base_gpu}"
            ));
            common::set_shell_settings(
                &dir,
                &[
                    (
                        "wallpaper_video.video",
                        video.display().to_string().to_variant(),
                    ),
                    ("wallpaper_video.enabled", true.to_variant()),
                ],
            );
            let deadline = Instant::now() + Duration::from_secs(30);
            let marker = format!("video {}: {codec}", video.display());
            while !shell.log_text().contains(&marker) && Instant::now() < deadline {
                sleep(Duration::from_millis(200));
            }
            let pid = shell.pid();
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
