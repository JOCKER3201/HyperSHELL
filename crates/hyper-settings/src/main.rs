// hyper-shell, no QML counterpart: the `hyper-settings` program, HyperDE's settings application (docs/SETTINGS.md
// sections 1 and 12.2).
//
// Owner: settings-core.

fn main() -> std::process::ExitCode {
    hyper_settings::cli::main()
}
