// SPDX-License-Identifier: AGPL-3.0-only

mod model;
mod service;
mod ui;

use std::process::ExitCode;

use gtk::{gio, glib, prelude::*};

fn main() -> ExitCode {
    match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => {}
        [flag] if flag == "--version" || flag == "-V" => {
            println!(
                "Signal Rust {} (Signal Desktop reference {}, libsignal {})",
                env!("CARGO_PKG_VERSION"),
                env!("SIGNAL_DESKTOP_TAG"),
                env!("LIBSIGNAL_TAG")
            );
            return ExitCode::SUCCESS;
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!("Signal Rust\n\nUsage: signal-rust");
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("Usage: signal-rust");
            return ExitCode::from(2);
        }
    }
    let worker = match service::Worker::start() {
        Ok(worker) => worker,
        Err(error) => {
            eprintln!("Couldn't start Signal Rust: {error}");
            return ExitCode::FAILURE;
        }
    };
    let commands = worker.commands.clone();
    let events = worker.events.clone();

    let app = gtk::Application::new(
        Some("io.github.Peaks2000.SignalRust"),
        gio::ApplicationFlags::NON_UNIQUE,
    );
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }
        ui::build(app, commands.clone(), events.clone());
    });
    let result = app.run_with_args(&["signal-rust"]);
    worker.stop();
    if result == glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
