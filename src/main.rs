// SPDX-License-Identifier: AGPL-3.0-only

mod model;
mod service;
mod ui;

use std::{
    cell::{Cell, RefCell},
    process::ExitCode,
    rc::Rc,
};

use gtk::{gio, glib, prelude::*};

const APP_ID: &str = "io.github.Peaks2000.SignalRust";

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
    let app = gtk::Application::new(Some(APP_ID), gio::ApplicationFlags::empty());
    let worker = Rc::new(RefCell::new(None));
    let failed = Rc::new(Cell::new(false));
    let running_worker = worker.clone();
    let startup_failed = failed.clone();

    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }
        let service = match service::Worker::start() {
            Ok(service) => service,
            Err(error) => {
                eprintln!("Couldn't start Signal Rust: {error}");
                startup_failed.set(true);
                app.quit();
                return;
            }
        };
        let commands = service.commands.clone();
        let events = service.events.clone();
        running_worker.replace(Some(service));
        ui::build(app, commands, events);
    });

    let result = app.run_with_args(&["signal-rust"]);
    if let Some(service) = worker.take() {
        service.stop();
    }
    if !failed.get() && result == glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
