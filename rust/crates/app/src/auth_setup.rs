//! Starts the askpass/secrets layer (ADR 0004/0022): `Auth` with the dialog windows as presenter, the system secret
//! store (macOS Keychain / Linux Secret Service) and the askpass socket. While another instance answers on the
//! socket, ours stays off (`AlreadyServed`, never taken over).

use std::path::PathBuf;
use std::sync::Arc;

use molecp_auth::{
    AskpassServer, Auth, AuthOptions, AuthSettings, BindError, KeySource, SealedStore, SystemRunner, UnlockMethod,
};
use molecp_engine::settings::Settings;

use crate::dialogs::Dialogs;

/// The bundled helper: next to the app binary (`Contents/MacOS/molecp-askpass`, Linux `/usr/bin` or the AppImage dir).
pub fn helper_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("molecp-askpass")))
        .unwrap_or_else(|| PathBuf::from("molecp-askpass"))
}

/// `ssh-keygen` next to the ssh binary (Homebrew OpenSSH on macOS, the system one on Linux).
fn ssh_keygen() -> PathBuf {
    [
        "/opt/homebrew/bin/ssh-keygen",
        "/usr/local/bin/ssh-keygen",
        "/usr/bin/ssh-keygen",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
    .unwrap_or_else(|| PathBuf::from("ssh-keygen"))
}

pub fn auth_settings(settings: &Settings) -> AuthSettings {
    AuthSettings {
        auto_fill: settings.askpass_auto_fill,
        lock_enabled: settings.secret_lock_enabled,
        lock_minutes: u32::try_from(settings.secret_lock_minutes.max(1)).unwrap_or(5),
    }
}

/// Where the master key comes from (ADR 0042). An invalid command in a hand-edited settings file stays a command
/// that fails visibly ("No command configured") – never a silent switch to the secret store.
pub fn key_source(settings: &Settings) -> KeySource {
    match settings.secret_key_source.command_line() {
        None => KeySource::SecretStore,
        Some(Ok(argv)) => KeySource::Command(argv),
        Some(Err(_)) => KeySource::Command(Vec::new()),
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
    // ADR 0042: the values in the sealed file, its key in the OS store (or a password manager); the former single
    // item is migrated on the first read
    let sealed = Arc::new(SealedStore::new(
        molecp_platform::paths::data_dir().join(molecp_ssh::sealed::FILE_NAME),
        os_store(molecp_auth::key_store_id()),
        os_store(molecp_auth::app_store_id()),
        Box::new(SystemRunner::default()),
        key_source(settings),
    ));
    let presenter: Arc<dyn molecp_auth::Presenter> = dialogs.clone();
    let auth = Auth::new(options, Box::new(sealed.clone()), presenter);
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
