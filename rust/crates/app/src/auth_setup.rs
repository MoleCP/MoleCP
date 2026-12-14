//! Starts the askpass/secrets layer (ADR 0004/0022): `Auth` with the dialog windows as presenter, the system secret
//! store (macOS Keychain / Linux Secret Service) and the askpass socket. While another instance answers on the
//! socket, ours stays off (`AlreadyServed`, never taken over).

use molecp_platform::tools;
use std::path::PathBuf;
use std::sync::Arc;

use molecp_auth::{AskpassServer, Auth, AuthOptions, AuthSettings, BindError, SealedStore, UnlockMethod};
use molecp_engine::settings::Settings;

use crate::dialogs::Dialogs;

/// The bundled helper: next to the app binary (`Contents/MacOS/molecp-askpass`, Linux `/usr/bin` or the AppImage dir).
pub fn helper_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| {
            exe.parent()
                .map(|dir| dir.join(tools::executable_name("molecp-askpass")))
        })
        .unwrap_or_else(|| PathBuf::from(tools::executable_name("molecp-askpass")))
}

/// `ssh-keygen` next to an ssh binary (Homebrew OpenSSH on macOS, the system one on Linux, Win32-OpenSSH).
fn ssh_keygen() -> PathBuf {
    let name = tools::executable_name("ssh-keygen");
    tools::ssh_candidates()
        .iter()
        .map(|ssh| ssh.with_file_name(&name))
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(name))
}

pub fn auth_settings(settings: &Settings) -> AuthSettings {
    AuthSettings {
        auto_fill: settings.askpass_auto_fill,
        lock_enabled: settings.secret_lock_enabled,
        lock_minutes: u32::try_from(settings.secret_lock_minutes.max(1)).unwrap_or(5),
        lock_with_password: settings.secret_lock_password,
    }
}

/// Creates `Auth` and tries to serve the askpass socket.
pub fn start(
    app: &tauri::AppHandle,
    dialogs: &Arc<Dialogs>,
    settings: &Settings,
) -> (Arc<Auth>, Arc<SealedStore>, Option<AskpassServer>) {
    let options = AuthOptions {
        helper: helper_path(),
        socket_path: molecp_platform::peer::askpass_socket_path(),
        ssh_keygen: ssh_keygen(),
        settings: auth_settings(settings),
        unlock: UnlockMethod::System,
    };
    // Keychain / Secret Service prompts must not leave the app's window behind another app (focus.rs).
    let os_store = |id| -> Box<dyn molecp_platform::secrets::SecretStore> {
        Box::new(crate::focus::FocusKeepingStore::new(
            app.clone(),
            molecp_platform::secrets::system_store(id),
        ))
    };
    // ADR 0043: the values in the sealed file, its key in the OS store; the former single item is migrated on the
    // first read
    let sealed = Arc::new(SealedStore::new(
        molecp_platform::paths::data_dir().join(molecp_ssh::sealed::FILE_NAME),
        os_store(molecp_auth::key_store_id()),
        os_store(molecp_auth::app_store_id()),
    ));
    let presenter: Arc<dyn molecp_auth::Presenter> = dialogs.clone();
    let auth = Auth::new(options, Box::new(sealed.clone()), presenter);
    auth.set_sealed(sealed.clone()); // the unlock password (ADR 0059)
    dialogs.set_auth(Arc::downgrade(&auth));
    let server = match auth.start_server() {
        Ok(server) => Some(server),
        Err(BindError::AlreadyServed(_)) => {
            eprintln!("askpass socket is served by another instance – logins from this app won't work");
            None
        }
        Err(e) => {
            eprintln!("askpass server could not start: {e}");
            None
        }
    };
    // The timeout lock needs a tick every second.
    let ticker = Arc::downgrade(&auth);
    std::thread::spawn(move || {
        while let Some(auth) = ticker.upgrade() {
            let _ = auth.tick();
            drop(auth);
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
    (auth, sealed, server)
}
