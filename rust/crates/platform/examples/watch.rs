//! Manual test of the watchers: prints network changes and security key plug/unplug events until Ctrl-C.
//!   rust/cargo run -p molecp-platform --example watch
//! Try: switch LAN ↔ WLAN, pull the LAN adapter with a VPN up, plug/unplug the `YubiKey`.
#![allow(clippy::print_stdout)]

use std::time::Duration;

use molecp_platform::{fido, net};

fn main() {
    match net::current_signature() {
        Ok(Some(s)) => println!("network: {s}"),
        Ok(None) => println!("network: offline (no default gateway)"),
        Err(e) => println!("network: {e}"),
    }
    let _network = net::NetworkWatcher::start(Box::new(|| {
        let now = molecp_platform::time::local_timestamp(molecp_platform::time::unix_now());
        match net::current_signature() {
            Ok(Some(s)) => println!("{now} network changed: {s}"),
            Ok(None) => println!("{now} network changed: offline"),
            Err(e) => println!("{now} network changed: {e}"),
        }
    }))
    .inspect_err(|e| println!("network watcher: {e}"));

    let keys = fido::SecurityKeyWatcher::start(fido::KeyCallbacks {
        on_plugged: Some(Box::new(|| println!("security key plugged in"))),
        on_removed: Some(Box::new(|| println!("last security key removed"))),
    });
    match &keys {
        Ok(w) => println!("security key present: {}", w.is_present()),
        Err(e) => println!("security key watcher: {e}"),
    }
    println!("watching – Ctrl-C to quit");
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}
