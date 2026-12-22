//! `kjk-save-editor`: a window for opening a kjk save, changing it and
//! writing it back.

// A window program on Windows: no console beside it in a release build.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ui;

use std::process::ExitCode;

use save_editor::model::import::{self, Command};

/// A release build on Windows has no console of its own, so what the
/// command line prints goes to the console of the program that started the
/// editor, when it has one. The window alone never attaches, so closing
/// that console does not close the editor.
#[cfg(all(windows, not(debug_assertions)))]
fn attach_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: AttachConsole takes a process id and fails harmlessly when
    // the parent has no console.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

fn main() -> ExitCode {
    // Register the built-in stage plugins so sim worlds build without an unset plugin error.
    sim::set_default_stage_plugins(combat_builtin::stage_plugins());
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let command = import::parse(&args);
    #[cfg(all(windows, not(debug_assertions)))]
    if command != Ok(Command::Window) {
        attach_console();
    }
    match command {
        Err(why) => {
            eprintln!("kjk-save-editor: {why}\n\n{}", import::USAGE);
            ExitCode::from(2)
        }
        Ok(Command::Help) => {
            println!(
                "kjk save editor {}\n{}",
                save_editor::VERSION,
                import::USAGE
            );
            ExitCode::SUCCESS
        }
        Ok(Command::Import(options)) => import_save(&options),
        Ok(Command::Window) => match std::env::var_os("KJK_EDITOR_PICTURES") {
            Some(folder) => pictures(&std::path::PathBuf::from(folder)),
            None => match window() {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("kjk save editor: {error}");
                    ExitCode::FAILURE
                }
            },
        },
    }
}

/// Pictures of the import window's states, drawn without a window, into
/// `folder` (`ui::pictures`).
fn pictures(folder: &std::path::Path) -> ExitCode {
    let written = save_editor::model::fonts::system()
        .map_err(|why| format!("no font to draw with: {why}"))
        .and_then(|fonts| ui::pictures(folder, fonts));
    match written {
        Ok(written) => {
            eprintln!(
                "{} pictures written into {}",
                written.len(),
                folder.display()
            );
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("kjk save editor: {why}");
            ExitCode::FAILURE
        }
    }
}

/// `kjk-save-editor --import`: the import printed, and its report written
/// where `--report` names.
fn import_save(options: &import::Options) -> ExitCode {
    let discovery = save_editor::model::locate::discovery();
    let outcome = import::run(options, &discovery, import::logs().as_deref());
    print!("{}", outcome.text);
    if let Some(file) = &options.report
        && let Err(error) = std::fs::write(file, &outcome.text)
    {
        eprintln!(
            "The report could not be written to {}: {error}",
            file.display()
        );
        return ExitCode::FAILURE;
    }
    if outcome.succeeded {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The editor's window, until it closes.
fn window() -> eframe::Result {
    // The system's own font (none ships with the editor): without one there
    // is no window to write in, so say so and stop.
    let fonts = match save_editor::model::fonts::system() {
        Ok(fonts) => fonts,
        Err(why) => {
            let words = format!(
                "kjk save editor cannot start: {why}. Install a common font (DejaVu Sans or Noto Sans on Linux) and try again."
            );
            eprintln!("{words}");
            rfd::MessageDialog::new()
                .set_title("kjk save editor")
                .set_description(&words)
                .set_level(rfd::MessageLevel::Error)
                .show();
            std::process::exit(1);
        }
    };
    let title = format!("kjk save editor {}", save_editor::VERSION);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size([1100.0, 680.0])
            .with_min_inner_size([720.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        &title,
        options,
        Box::new(|cc| {
            ui::use_fonts(&cc.egui_ctx, fonts);
            Ok(Box::new(ui::App::new(&cc.egui_ctx)))
        }),
    )
}
