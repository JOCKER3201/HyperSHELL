# hyper-shell (Rust)

Version 0.0.1. hyper-shell, Android's system interface ported from AOSP as a
desktop shell, ported from QML/JS to Rust on HyperTK, one module at a time,
with its tests. The QML original is the reference for every behaviour.

The shell runs only inside HyperWM, the way a GNOME shell runs inside its
compositor: one binary, `hyper-shell`, is HyperWM with the shell built in. The
shell talks to HyperWM through the `hyperwm-embed` contract and draws on
HyperTK's embedded backend; it has no Wayland client connection of its own.

- `docs/PORT-MAP.md`: every QML, JS and GLSL file and its Rust counterpart,
  the sizes, the tests and the order of the port.
- `docs/SHELL.md`: the shell's structure in Rust and the contract of phase P1
  (the context, screens, modules, windows, IPC, dev hooks, settings, theme).
- `docs/SHELL-P7.md`: the shell inside HyperWM (the embed contract, the host
  calls, the gaps).
- `crates/hyper-shell-logic`: the JS modules with their tests (phase P0).
- `crates/hyper-shell`: the shell (library) and the `hyper-shell` binary,
  HyperWM with the shell inside. HyperDE starts it with `start-hyperwm --path
  hyper-shell`; it is installed at `/usr/lib/hyper-shell-rust/bin/hyper-shell`
  with its data in `<executable's directory>/../share/hyper-shell`, and has no
  entry in `/usr/bin`. Its command line is the compositor's, plus `hyper-shell
  ipc TARGET FUNCTION [ARGS]` for the shell's IPC.
- `crates/hyper-settings`: HyperDE's settings application (its own window and
  services, a Wayland client of HyperWM; `docs/SETTINGS.md`). The shell opens
  or raises it and runs its session tasks.
- `crates/hyper-screenshot`, `crates/hyper-dialog`: separate applications,
  Wayland clients of HyperWM (`docs/SCREENSHOT.md`, `docs/DIALOG.md`).
- `data/`: the packaged defaults (`data/defaults/hyper-shell.lua`), the PAM
  service file and the fonts with their licences.

## License

Apache License 2.0, see `LICENSE`.
