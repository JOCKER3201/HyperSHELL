# hyper-shell (Rust)

Version 0.0.1. hyper-shell, Android's system interface ported from AOSP as a
desktop shell, ported from QML/JS to Rust on HyperTK, one module at a time,
with its tests. The QML original is the reference for every behaviour.

- `docs/PORT-MAP.md`: every QML, JS and GLSL file and its Rust counterpart,
  the sizes, the tests and the order of the port.
- `docs/SHELL.md`: the shell's structure in Rust and the contract of phase P1
  (the context, screens, modules, windows, IPC, dev hooks, settings, theme).
- `crates/hyper-shell-logic`: the JS modules with their tests (phase P0).
- `crates/hyper-shell`: the `hyper-shell` binary (phase P1 on).
- `data/`: the GSettings schema `org.hyperde.shell` and the fonts with their
  licences.

## License

Apache License 2.0, see `LICENSE`.
