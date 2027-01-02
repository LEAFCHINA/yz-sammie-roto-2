//! Dev-only preview harness for visually inspecting YZ Sammie roto 2 Win32 dialogs.
//! Usage (Windows):
//!   cargo run --example preview_dialogs -- --help --lang zh [--auto-close-ms 3000]
//!   cargo run --example preview_dialogs -- --progress --lang en [--auto-close-ms 3000]
//!   cargo run --example preview_dialogs -- --missing-env --lang zh [--auto-close-ms 3000]
//!   cargo run --example preview_dialogs -- --setup --lang zh [--auto-close-ms 3000]

#[cfg(windows)]
fn main() {
    use std::env;

    use sammie_roto_2::i18n::Lang;
    use sammie_roto_2::ui::{
        StartupProgressWindow, show_help_dialog_with_timeout, show_missing_env_dialog_with_timeout,
        show_setup_notice_dialog_with_timeout,
    };

    let args: Vec<String> = env::args().skip(1).collect();
    let mut mode = "help";
    let mut lang = Lang::ZhCn;
    let mut auto_close_ms: Option<u64> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" => mode = "help",
            "--progress" => mode = "progress",
            "--missing-env" => mode = "missing-env",
            "--setup" => mode = "setup",
            "--lang" => {
                if let Some(v) = args.get(i + 1)
                    && let Some(parsed) = Lang::parse_tag(v)
                {
                    lang = parsed;
                }
                i += 1;
            }
            "--auto-close-ms" => {
                if let Some(v) = args.get(i + 1)
                    && let Ok(ms) = v.parse::<u64>()
                {
                    auto_close_ms = Some(ms);
                }
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }

    match mode {
        "progress" => {
            let w = StartupProgressWindow::open(lang, auto_close_ms);
            w.update(45, 3.2);
            w.join();
        }
        "missing-env" => {
            let action = show_missing_env_dialog_with_timeout(lang, false, auto_close_ms);
            println!("MissingEnvAction: {action:?}");
        }
        "setup" => {
            show_setup_notice_dialog_with_timeout(
                lang,
                "demo: worker .venv not found",
                auto_close_ms,
            );
        }
        _ => {
            show_help_dialog_with_timeout(lang, auto_close_ms);
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("preview_dialogs is Windows-only");
}
