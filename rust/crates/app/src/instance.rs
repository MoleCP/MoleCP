//! One running app per user (ADR 0064 addendum 2026-12-24): what a second start does – `molecp_platform::instance` has
//! the endpoint and the rules. Not on macOS, where `LaunchServices` activates the running bundle.

use molecp_platform::instance::{self, Instance, Request, Start};
use std::time::Duration;
use tauri::{AppHandle, Manager as _};

/// Argument of the "Open at login" entry on Windows and Linux: a start by the system never opens or brings up a window
/// when the app runs already (the user was faster than the login items).
pub const AUTOSTART_ARGUMENT: &str = "--autostart";

/// How long the running app may take to show its window – it may still be starting itself right after the login.
const PATIENCE: Duration = Duration::from_secs(20);

const NOT_ANSWERING: &str = "MoleCP is running already but does not answer.\n\nEnd it and start again? Its open \
                             connections and mounts end.";

/// Called first in `main`, before settings, sockets, tray or web view: ends this process when another app took over.
/// `None` = runs without the check (macOS, or it does not work here).
pub fn claim(args: &[std::ffi::OsString]) -> Option<Instance> {
    if cfg!(target_os = "macos") {
        return None;
    }
    let request = if args.iter().any(|a| a == AUTOSTART_ARGUMENT) {
        Request::Background
    } else {
        Request::Show
    };
    let endpoint = instance::endpoint();
    let mut asked = false;
    loop {
        match instance::claim(&endpoint, request, PATIENCE) {
            Start::First(instance) => return Some(instance),
            Start::HandedOver => std::process::exit(0),
            // a start at login never asks; a second "not answering" after ending it: rather start than never
            Start::NotAnswering(_) if request == Request::Background => std::process::exit(0),
            Start::NotAnswering(Some(pid)) if !asked => {
                asked = true;
                if !ask_yes_no(NOT_ANSWERING) {
                    std::process::exit(0);
                }
                if !instance::end_unresponsive(pid) {
                    eprintln!("the process {pid} is not MoleCP – left alone");
                    return None;
                }
            }
            Start::NotAnswering(_) => {
                eprintln!("another MoleCP does not answer – starting beside it");
                return None;
            }
            Start::Unchecked(why) => {
                eprintln!("no check for a running MoleCP: {why}");
                return None;
            }
        }
    }
}

/// The app is up: later starts bring its window to the front.
pub fn serve(instance: &Instance, app: &AppHandle) {
    let app = app.clone();
    instance.ready(move |request| {
        if request == Request::Background {
            return;
        }
        // Not on the main thread: building a web view there deadlocks on Windows (rules 25-rust → Tauri).
        if app.get_webview_window("setup").is_some() {
            let _ = crate::commands::connect::windows::open_setup(&app); // still setting up: that window
        } else {
            crate::commands::show_main(&app);
        }
        // Answered only once the main thread got to it – an app that hangs must not look like one that showed its window.
        let (done, shown) = std::sync::mpsc::channel();
        if app
            .run_on_main_thread(move || {
                let _ = done.send(());
            })
            .is_ok()
        {
            let _ = shown.recv();
        }
    });
}

/// A question before Tauri runs: a system message box (Windows) or a GTK dialog (Linux, GTK is the app's toolkit there).
fn ask_yes_no(text: &str) -> bool {
    #[cfg(windows)]
    return molecp_platform::ffi::windows::ask_yes_no("MoleCP", text);
    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::{DialogExt as _, GtkWindowExt as _};
        if let Err(e) = gtk::init() {
            eprintln!("{text} ({e})");
            return false;
        }
        let dialog = gtk::MessageDialog::new(
            None::<&gtk::Window>,
            gtk::DialogFlags::empty(),
            gtk::MessageType::Warning,
            gtk::ButtonsType::YesNo,
            text,
        );
        dialog.set_title("MoleCP");
        dialog.set_default_response(gtk::ResponseType::No);
        let answer = dialog.run();
        dialog.close();
        return answer == gtk::ResponseType::Yes;
    }
    #[allow(unreachable_code)]
    {
        let _ = text;
        false
    }
}
