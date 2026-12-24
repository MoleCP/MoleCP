//! Is a FIDO security key (e.g. `YubiKey`) plugged in?
//!
//! Logins with a security key identity wait while none is present – instead of failing right away (e.g. reconnecting
//! after a network change while the key was pulled together with the dock) – and start as soon as one is plugged in.
//! Pulling the last key can end connections / lock secrets (engine, settings `keyRemovalWatch`).
//!
//! The device is **never opened**: no PIN attempt, no conflict with ssh using the key, no Input Monitoring prompt.
//! - macOS: `IOKit` matching notifications on `IOHIDDevice` with `PrimaryUsagePage = 0xF1D0` (registry only, never
//!   `IOHIDManagerOpen`), on an own thread with its own run loop.
//! - Linux: kernel uevents (`NETLINK_KOBJECT_UEVENT`, plain socket, no libudev) for the `hidraw` subsystem as a
//!   trigger, then the usage page from `/sys/class/hidraw/*/device/report_descriptor` (sysfs, world readable) – never
//!   `/dev/hidraw*`. Without the uevent socket (container, restricted kernel) sysfs is polled every 2 s.
//! - Windows (ADR 0064): the device manager's list of present HID devices, polled every 2 s – a FIDO interface carries
//!   the usage page in its hardware ids (`HID_DEVICE_UP:F1D0_U:0001`); Windows refuses to open FIDO devices to
//!   non-admin processes anyway (`WebAuthn` owns them).

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::net::Callback;

/// FIDO alliance HID usage page.
pub const FIDO_USAGE_PAGE: u16 = 0xF1D0;

#[derive(Debug)]
pub enum FidoError {
    Io(std::io::Error),
    /// `IOKit` refused the notification (code from `IOServiceAddMatchingNotification`).
    IoKit(i32),
    Unsupported,
}

impl fmt::Display for FidoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "security key watcher failed: {e}"),
            Self::IoKit(code) => write!(f, "security key watcher failed (IOKit error {code:#x})"),
            Self::Unsupported => f.write_str("security key detection is not supported on this OS yet"),
        }
    }
}

impl std::error::Error for FidoError {}

/// Change of the "a key is present" state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    /// The first key appeared.
    Plugged,
    /// The last key is gone.
    Removed,
}

/// Set of present FIDO devices (pure): reports only present ↔ absent transitions.
#[derive(Debug, Default, Clone)]
pub struct DeviceTracker {
    devices: BTreeSet<String>,
}

impl DeviceTracker {
    pub fn is_present(&self) -> bool {
        !self.devices.is_empty()
    }

    fn transition(was: bool, now: bool) -> Option<Transition> {
        match (was, now) {
            (false, true) => Some(Transition::Plugged),
            (true, false) => Some(Transition::Removed),
            _ => None,
        }
    }

    pub fn add<I: IntoIterator<Item = String>>(&mut self, ids: I) -> Option<Transition> {
        let was = self.is_present();
        self.devices.extend(ids);
        Self::transition(was, self.is_present())
    }

    pub fn remove<I: IntoIterator<Item = String>>(&mut self, ids: I) -> Option<Transition> {
        let was = self.is_present();
        for id in ids {
            self.devices.remove(&id);
        }
        Self::transition(was, self.is_present())
    }

    /// Replaces the set with a fresh scan.
    pub fn replace(&mut self, ids: BTreeSet<String>) -> Option<Transition> {
        let was = self.is_present();
        self.devices = ids;
        Self::transition(was, self.is_present())
    }
}

/// Usage pages of the top-level application collections of a HID report descriptor.
///
/// Items: prefix byte `tag(4) type(2) size(2)` (size 3 = 4 bytes), long items `0xFE len tag data`. Usage Page is the
/// global item `0x04|size` (FIDO: `06 D0 F1`); Push/Pop (`0xA4`/`0xB4`) save/restore it; a Collection (`0xA0|size`)
/// with data 1 (application) at depth 0 records the current page; End Collection is `0xC0`.
pub fn top_level_usage_pages(descriptor: &[u8]) -> Vec<u16> {
    let mut pages = Vec::new();
    let mut usage_page: u32 = 0;
    let mut stack: Vec<u32> = Vec::new();
    let mut depth: usize = 0;
    let mut i = 0;
    while i < descriptor.len() {
        let prefix = descriptor[i];
        if prefix == 0xFE {
            // long item: size byte, tag byte, data
            let size = descriptor.get(i + 1).map_or(0, |s| usize::from(*s));
            i += 3 + size;
            continue;
        }
        let size = match prefix & 0x03 {
            3 => 4,
            n => usize::from(n),
        };
        let Some(data) = descriptor.get(i + 1..i + 1 + size) else {
            break;
        };
        let value = data.iter().rev().fold(0u32, |acc, b| (acc << 8) | u32::from(*b));
        match prefix & 0xFC {
            0x04 => usage_page = value,
            0xA4 => stack.push(usage_page),
            0xB4 => usage_page = stack.pop().unwrap_or(usage_page),
            0xA0 => {
                if depth == 0 && value == 1 {
                    pages.push(u16::try_from(usage_page & 0xFFFF).unwrap_or(0));
                }
                depth += 1;
            }
            0xC0 => depth = depth.saturating_sub(1),
            _ => {}
        }
        i += 1 + size;
    }
    pages
}

/// The descriptor belongs to a FIDO (CTAPHID) interface.
pub fn is_fido_descriptor(descriptor: &[u8]) -> bool {
    top_level_usage_pages(descriptor).contains(&FIDO_USAGE_PAGE)
}

/// The `SUBSYSTEM=` of a kernel uevent (`add@/devices/…\0ACTION=add\0SUBSYSTEM=hidraw\0…`).
pub fn uevent_subsystem(message: &[u8]) -> Option<&str> {
    message
        .split(|&b| b == 0)
        .filter_map(|f| std::str::from_utf8(f).ok())
        .find_map(|f| f.strip_prefix("SUBSYSTEM="))
}

/// FIDO hidraw devices under `root` (`/sys/class/hidraw`): names whose report descriptor has the FIDO usage page.
pub fn scan_hidraw(root: &Path) -> BTreeSet<String> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return BTreeSet::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_owned();
            let descriptor = std::fs::read(root.join(&name).join("device/report_descriptor")).ok()?;
            is_fido_descriptor(&descriptor).then_some(name)
        })
        .collect()
}

/// Windows: a HID device whose hardware or compatible ids name the FIDO usage page (`HID_DEVICE_UP:F1D0_U:0001`).
pub fn is_fido_compatible_id(ids: &[String]) -> bool {
    ids.iter()
        .any(|id| id.to_ascii_uppercase().starts_with("HID_DEVICE_UP:F1D0"))
}

/// The identity is a security key: its public key type starts with `sk-` (e.g. `sk-ssh-ed25519@openssh.com`).
/// Without a readable `.pub` file the usual file name (`id_ed25519_sk`) decides.
pub fn is_security_key_identity(path: &str) -> bool {
    let expanded = crate::paths::expand_tilde(path);
    let mut public = expanded.clone().into_os_string();
    public.push(".pub");
    if let Ok(text) = std::fs::read_to_string(&public) {
        return text.trim().starts_with("sk-");
    }
    expanded
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with("_sk"))
}

/// Watches for FIDO keys on its own thread. Callbacks run on that thread and only for changes **after** start
/// (a key present at start is not reported – read [`Self::is_present`] instead).
/// Dropping the watcher stops the thread.
pub struct SecurityKeyWatcher {
    present: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for SecurityKeyWatcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecurityKeyWatcher")
            .field("present", &self.is_present())
            .finish_non_exhaustive()
    }
}

/// Callbacks of the watcher.
pub struct KeyCallbacks {
    pub on_plugged: Option<Callback>,
    pub on_removed: Option<Callback>,
}

impl fmt::Debug for KeyCallbacks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyCallbacks")
            .field("on_plugged", &self.on_plugged.is_some())
            .field("on_removed", &self.on_removed.is_some())
            .finish()
    }
}

impl KeyCallbacks {
    #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))] // Windows watcher: phase 3
    fn emit(&self, transition: Option<Transition>) {
        let callback = match transition {
            Some(Transition::Plugged) => self.on_plugged.as_ref(),
            Some(Transition::Removed) => self.on_removed.as_ref(),
            None => None,
        };
        if let Some(callback) = callback {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(callback));
        }
    }
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
const STOP_CHECK: Duration = Duration::from_millis(500);

impl SecurityKeyWatcher {
    /// Starts watching; returns after the initial device scan (so [`Self::is_present`] is valid right away).
    pub fn start(callbacks: KeyCallbacks) -> Result<Self, FidoError> {
        let present = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), FidoError>>();
        let (p, s) = (Arc::clone(&present), Arc::clone(&stop));
        let thread = std::thread::Builder::new()
            .name("molecp-security-key-watcher".into())
            .spawn(move || imp::run(&p, &s, &callbacks, &ready_tx))
            .map_err(FidoError::Io)?;
        let ready = ready_rx.recv_timeout(Duration::from_secs(5)).unwrap_or(Ok(()));
        let watcher = Self {
            present,
            stop,
            thread: Some(thread),
        };
        ready.map(|()| watcher)
    }

    /// At least one FIDO key is plugged in.
    pub fn is_present(&self) -> bool {
        self.present.load(Ordering::Relaxed)
    }
}

impl Drop for SecurityKeyWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{DeviceTracker, FidoError, KeyCallbacks, STOP_CHECK};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::Sender;

    pub fn run(
        present: &AtomicBool,
        stop: &AtomicBool,
        callbacks: &KeyCallbacks,
        ready: &Sender<Result<(), FidoError>>,
    ) {
        let mut tracker = DeviceTracker::default();
        let initial = std::cell::Cell::new(true);
        let mut on_change = |ids: &[u64], added: bool| {
            if ids.is_empty() {
                return;
            }
            let ids = ids.iter().map(u64::to_string);
            let transition = if added { tracker.add(ids) } else { tracker.remove(ids) };
            present.store(tracker.is_present(), Ordering::Relaxed);
            if !initial.get() {
                callbacks.emit(transition);
            }
        };
        let mut monitor = match iokit::Monitor::new(i32::from(super::FIDO_USAGE_PAGE), &mut on_change) {
            Ok(m) => m,
            Err(code) => {
                let _ = ready.send(Err(FidoError::IoKit(code)));
                return;
            }
        };
        monitor.drain_existing();
        initial.set(false);
        let _ = ready.send(Ok(()));
        while !stop.load(Ordering::Relaxed) {
            monitor.run_for(STOP_CHECK);
        }
    }

    /// `IOKit` / CoreFoundation FFI (registry matching notifications only – no device is opened).
    mod iokit {
        #![allow(unsafe_code, non_camel_case_types, non_upper_case_globals)]
        use std::ffi::{c_char, c_int, c_void};
        use std::time::Duration;

        type kern_return_t = c_int;
        type mach_port_t = u32;
        type io_object_t = mach_port_t;
        type io_iterator_t = io_object_t;
        type IONotificationPortRef = *mut c_void;
        type CFTypeRef = *const c_void;
        type CFRunLoopSourceRef = *mut c_void;
        type CFRunLoopRef = *mut c_void;
        type CFStringRef = *const c_void;
        type CFMutableDictionaryRef = *mut c_void;
        type CFIndex = isize;
        type IOServiceMatchingCallback = extern "C" fn(refcon: *mut c_void, iterator: io_iterator_t);

        const KERN_SUCCESS: kern_return_t = 0;
        const kIOMainPortDefault: mach_port_t = 0; // MACH_PORT_NULL
        const kCFStringEncodingUTF8: u32 = 0x0800_0100;
        const kCFNumberSInt32Type: CFIndex = 3;

        #[link(name = "IOKit", kind = "framework")]
        unsafe extern "C" {
            fn IONotificationPortCreate(main_port: mach_port_t) -> IONotificationPortRef;
            fn IONotificationPortDestroy(port: IONotificationPortRef);
            fn IONotificationPortGetRunLoopSource(port: IONotificationPortRef) -> CFRunLoopSourceRef;
            fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
            fn IOServiceAddMatchingNotification(
                port: IONotificationPortRef,
                notification_type: *const c_char,
                matching: CFMutableDictionaryRef,
                callback: IOServiceMatchingCallback,
                refcon: *mut c_void,
                notification: *mut io_iterator_t,
            ) -> kern_return_t;
            fn IOIteratorNext(iterator: io_iterator_t) -> io_object_t;
            fn IORegistryEntryGetRegistryEntryID(entry: io_object_t, id: *mut u64) -> kern_return_t;
            fn IOObjectRelease(object: io_object_t) -> kern_return_t;
        }

        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" {
            static kCFRunLoopDefaultMode: CFStringRef;
            fn CFRunLoopGetCurrent() -> CFRunLoopRef;
            fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFStringRef);
            fn CFRunLoopRunInMode(mode: CFStringRef, seconds: f64, return_after_source_handled: u8) -> i32;
            fn CFStringCreateWithCString(alloc: CFTypeRef, c_str: *const c_char, encoding: u32) -> CFStringRef;
            fn CFNumberCreate(alloc: CFTypeRef, the_type: CFIndex, value: *const c_void) -> CFTypeRef;
            fn CFDictionarySetValue(dict: CFMutableDictionaryRef, key: CFTypeRef, value: CFTypeRef);
            fn CFRelease(cf: CFTypeRef);
        }

        type Sink<'a> = dyn FnMut(&[u64], bool) + 'a;

        /// Context passed as `refcon`: heap allocated (stable address), freed in `Drop` after the port is destroyed.
        /// Only ever accessed through the raw pointer, on the Monitor's thread.
        struct Context<'a> {
            sink: &'a mut Sink<'a>,
        }

        pub struct Monitor<'a> {
            port: IONotificationPortRef,
            iterators: Vec<(io_iterator_t, bool)>,
            context: *mut Context<'a>,
        }

        fn drain(context: &mut Context<'_>, iterator: io_iterator_t, added: bool) {
            let mut ids = Vec::new();
            loop {
                // SAFETY: `iterator` is a valid notification iterator owned by the Monitor.
                let service = unsafe { IOIteratorNext(iterator) };
                if service == 0 {
                    break;
                }
                let mut id = 0u64;
                // SAFETY: `service` is a valid registry entry returned by IOIteratorNext; released right after.
                unsafe {
                    if IORegistryEntryGetRegistryEntryID(service, &raw mut id) == KERN_SUCCESS {
                        ids.push(id);
                    }
                    IOObjectRelease(service);
                }
            }
            (context.sink)(&ids, added);
        }

        extern "C" fn on_added(refcon: *mut c_void, iterator: io_iterator_t) {
            // SAFETY: refcon is the Context of a live Monitor; callbacks only run on the Monitor's thread inside
            // CFRunLoopRunInMode, never concurrently with another use of the context.
            let context = unsafe { &mut *refcon.cast::<Context<'_>>() };
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drain(context, iterator, true)));
        }

        extern "C" fn on_removed(refcon: *mut c_void, iterator: io_iterator_t) {
            // SAFETY: see `on_added`.
            let context = unsafe { &mut *refcon.cast::<Context<'_>>() };
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drain(context, iterator, false)));
        }

        /// `IOServiceMatching("IOHIDDevice")` + `PrimaryUsagePage = usage_page` (the dictionary is consumed by
        /// `IOServiceAddMatchingNotification`).
        fn matching(usage_page: i32) -> Option<CFMutableDictionaryRef> {
            // SAFETY: C string literals are NUL terminated; created CF objects are released after being added to
            // the dictionary (which retains them).
            unsafe {
                let dict = IOServiceMatching(c"IOHIDDevice".as_ptr());
                if dict.is_null() {
                    return None;
                }
                let key =
                    CFStringCreateWithCString(std::ptr::null(), c"PrimaryUsagePage".as_ptr(), kCFStringEncodingUTF8);
                let value = CFNumberCreate(std::ptr::null(), kCFNumberSInt32Type, (&raw const usage_page).cast());
                if !key.is_null() && !value.is_null() {
                    CFDictionarySetValue(dict, key, value);
                }
                if !key.is_null() {
                    CFRelease(key);
                }
                if !value.is_null() {
                    CFRelease(value);
                }
                Some(dict)
            }
        }

        impl<'a> Monitor<'a> {
            /// Registers first-match and terminated notifications on a new port attached to this thread's run loop.
            pub fn new(usage_page: i32, sink: &'a mut Sink<'a>) -> Result<Self, i32> {
                // SAFETY: plain IOKit/CF calls; the port is destroyed in Drop; the run loop source belongs to the
                // port and is added to the current thread's run loop.
                let port = unsafe { IONotificationPortCreate(kIOMainPortDefault) };
                if port.is_null() {
                    return Err(-1);
                }
                let context = Box::into_raw(Box::new(Context { sink }));
                let mut monitor = Self {
                    port,
                    iterators: Vec::new(),
                    context,
                };
                // SAFETY: valid port; kCFRunLoopDefaultMode is a CF constant.
                unsafe {
                    CFRunLoopAddSource(
                        CFRunLoopGetCurrent(),
                        IONotificationPortGetRunLoopSource(port),
                        kCFRunLoopDefaultMode,
                    );
                }
                let refcon = context.cast::<c_void>();
                let kinds: [(&std::ffi::CStr, IOServiceMatchingCallback, bool); 2] = [
                    (c"IOServiceFirstMatch", on_added, true),
                    (c"IOServiceTerminate", on_removed, false),
                ];
                for (kind, callback, added) in kinds {
                    let dict = matching(usage_page).ok_or(-1)?;
                    let mut iterator: io_iterator_t = 0;
                    // SAFETY: valid port, consumed dictionary, refcon outlives the port (destroyed first in Drop).
                    let r = unsafe {
                        IOServiceAddMatchingNotification(port, kind.as_ptr(), dict, callback, refcon, &raw mut iterator)
                    };
                    if r != KERN_SUCCESS {
                        return Err(r);
                    }
                    monitor.iterators.push((iterator, added));
                }
                Ok(monitor)
            }

            /// Reads the devices already present; draining also arms the notifications.
            pub fn drain_existing(&mut self) {
                for &(iterator, added) in &self.iterators {
                    // SAFETY: the context pointer is valid until Drop; used on this thread only, not concurrently
                    // with a callback (those run inside `run_for`).
                    let context = unsafe { &mut *self.context };
                    drain(context, iterator, added);
                }
            }

            #[allow(clippy::unused_self)] // ties the call to a live Monitor (its port feeds this run loop)
            /// Runs this thread's run loop (delivers the notifications) for at most `duration`.
            pub fn run_for(&self, duration: Duration) {
                // SAFETY: plain run loop call on the current thread.
                let r = unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, duration.as_secs_f64(), 0) };
                if r == 1 {
                    // kCFRunLoopRunFinished: no sources (should not happen) – avoid a busy loop
                    std::thread::sleep(duration);
                }
            }
        }

        impl Drop for Monitor<'_> {
            fn drop(&mut self) {
                // SAFETY: destroying the port removes its run loop source, so no callback uses the context
                // afterwards; iterators are released once.
                unsafe {
                    IONotificationPortDestroy(self.port);
                    for &(iterator, _) in &self.iterators {
                        IOObjectRelease(iterator);
                    }
                    drop(Box::from_raw(self.context));
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{DeviceTracker, FidoError, KeyCallbacks, STOP_CHECK, scan_hidraw, uevent_subsystem};
    use crate::net::sys;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::Sender;
    use std::time::{Duration, Instant};

    const HIDRAW: &str = "/sys/class/hidraw";
    const POLL_INTERVAL: Duration = Duration::from_secs(2);

    /// Waits up to `STOP_CHECK` for uevents; true when one is about `hidraw` (or events were lost: `ENOBUFS`).
    fn hidraw_event(fd: &std::os::fd::OwnedFd, buffer: &mut [u8]) -> bool {
        if !sys::poll_readable(fd, STOP_CHECK).unwrap_or(false) {
            return false;
        }
        let mut hid = false;
        for _ in 0..1024 {
            match sys::recv_nonblocking(fd, buffer) {
                Ok(Some(n)) => hid |= uevent_subsystem(&buffer[..n]) == Some("hidraw"),
                Ok(None) => break,
                Err(_) => return true,
            }
        }
        hid
    }

    pub fn run(
        present: &AtomicBool,
        stop: &AtomicBool,
        callbacks: &KeyCallbacks,
        ready: &Sender<Result<(), FidoError>>,
    ) {
        let mut tracker = DeviceTracker::default();
        tracker.replace(scan_hidraw(Path::new(HIDRAW)));
        present.store(tracker.is_present(), Ordering::Relaxed);
        // group 1 = kernel uevents (receiving them needs no privileges)
        let socket = sys::netlink_socket(libc::NETLINK_KOBJECT_UEVENT, 1).ok();
        let _ = ready.send(Ok(()));
        let mut buffer = vec![0u8; 16 * 1024];
        let mut last_scan = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            let rescan = if let Some(fd) = &socket {
                hidraw_event(fd, &mut buffer)
            } else {
                std::thread::sleep(STOP_CHECK);
                last_scan.elapsed() >= POLL_INTERVAL
            };
            if rescan {
                last_scan = Instant::now();
                let transition = tracker.replace(scan_hidraw(Path::new(HIDRAW)));
                present.store(tracker.is_present(), Ordering::Relaxed);
                callbacks.emit(transition);
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::{DeviceTracker, FidoError, KeyCallbacks, is_fido_compatible_id};
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::Sender;
    use std::time::{Duration, Instant};

    const POLL_INTERVAL: Duration = Duration::from_secs(2);
    const STOP_CHECK: Duration = Duration::from_millis(500);

    fn scan() -> std::io::Result<BTreeSet<String>> {
        Ok(crate::ffi::windows::hid_devices()?
            .into_iter()
            .filter(|(_, ids)| is_fido_compatible_id(ids))
            .map(|(id, _)| id)
            .collect())
    }

    pub fn run(
        present: &AtomicBool,
        stop: &AtomicBool,
        callbacks: &KeyCallbacks,
        ready: &Sender<Result<(), FidoError>>,
    ) {
        let mut tracker = DeviceTracker::default();
        match scan() {
            Ok(devices) => {
                tracker.replace(devices);
            }
            Err(e) => {
                let _ = ready.send(Err(FidoError::Io(e)));
                return;
            }
        }
        present.store(tracker.is_present(), Ordering::Relaxed);
        let _ = ready.send(Ok(()));
        let mut last_scan = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(STOP_CHECK);
            if last_scan.elapsed() < POLL_INTERVAL {
                continue;
            }
            last_scan = Instant::now();
            // a failed scan changes nothing (never a "removed" on a read error – it could end connections)
            if let Ok(devices) = scan() {
                let transition = tracker.replace(devices);
                present.store(tracker.is_present(), Ordering::Relaxed);
                callbacks.emit(transition);
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod imp {
    use super::{FidoError, KeyCallbacks};
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::Sender;

    pub fn run(
        _present: &AtomicBool,
        _stop: &AtomicBool,
        _callbacks: &KeyCallbacks,
        ready: &Sender<Result<(), FidoError>>,
    ) {
        let _ = ready.send(Err(FidoError::Unsupported));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// CTAPHID descriptor of a `YubiKey` 5 FIDO interface.
    const YUBIKEY_FIDO: [u8; 34] = [
        0x06, 0xD0, 0xF1, 0x09, 0x01, 0xA1, 0x01, 0x09, 0x20, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x40,
        0x81, 0x02, 0x09, 0x21, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x40, 0x91, 0x02, 0xC0,
    ];
    /// Boot keyboard (usage page 1, generic desktop).
    const KEYBOARD: [u8; 24] = [
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01,
        0x95, 0x08, 0x81, 0x02, 0xC0, 0x00,
    ];

    #[test]
    fn hid_descriptor_parsing() {
        assert_eq!(top_level_usage_pages(&YUBIKEY_FIDO), vec![0xF1D0]);
        assert!(is_fido_descriptor(&YUBIKEY_FIDO));
        assert_eq!(top_level_usage_pages(&KEYBOARD), vec![0x0001]);
        assert!(!is_fido_descriptor(&KEYBOARD));
        // composite: keyboard collection, then FIDO collection
        let composite: Vec<u8> = KEYBOARD[..23].iter().chain(YUBIKEY_FIDO.iter()).copied().collect();
        assert_eq!(top_level_usage_pages(&composite), vec![0x0001, 0xF1D0]);
        // usage page inside a nested collection does not count; push/pop restore the page
        let nested = [
            0x05, 0x01, 0xA1, 0x01, 0xA4, 0x06, 0xD0, 0xF1, 0xA1, 0x01, 0xC0, 0xB4, 0xC0, 0xA1, 0x01, 0xC0,
        ];
        assert_eq!(top_level_usage_pages(&nested), vec![0x0001, 0x0001]);
        // 4-byte usage page item and a long item are skipped correctly
        let long = [
            0xFE, 0x02, 0x10, 0xAA, 0xBB, 0x07, 0xD0, 0xF1, 0x00, 0x00, 0xA1, 0x01, 0xC0,
        ];
        assert_eq!(top_level_usage_pages(&long), vec![0xF1D0]);
        // truncated input does not panic
        assert!(top_level_usage_pages(&[0x06, 0xD0]).is_empty());
        assert!(top_level_usage_pages(&[]).is_empty());
    }

    #[test]
    fn tracker_transitions() {
        let mut t = DeviceTracker::default();
        assert_eq!(t.add(["a".to_owned()]), Some(Transition::Plugged));
        assert_eq!(t.add(["b".to_owned()]), None);
        assert_eq!(t.remove(["a".to_owned()]), None);
        assert_eq!(t.remove(["b".to_owned()]), Some(Transition::Removed));
        assert_eq!(t.remove(["x".to_owned()]), None);
        assert_eq!(t.replace(BTreeSet::from(["h3".to_owned()])), Some(Transition::Plugged));
        assert_eq!(t.replace(BTreeSet::new()), Some(Transition::Removed));
    }

    #[test]
    fn uevent_parsing() {
        let msg = b"add@/devices/pci0000:00/usb1/1-1/1-1:1.0/0003:1050:0407.0001/hidraw/hidraw3\0ACTION=add\0\
                    DEVPATH=/devices/x\0SUBSYSTEM=hidraw\0DEVNAME=hidraw3\0SEQNUM=4242\0";
        assert_eq!(uevent_subsystem(msg), Some("hidraw"));
        assert_eq!(
            uevent_subsystem(b"remove@/x\0ACTION=remove\0SUBSYSTEM=usb\0"),
            Some("usb")
        );
        assert_eq!(uevent_subsystem(b"libudev\0garbage"), None);
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("molecp-fido-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sysfs_scan() {
        let root = temp_dir("sysfs");
        for (name, descriptor) in [("hidraw0", &KEYBOARD[..]), ("hidraw3", &YUBIKEY_FIDO[..])] {
            std::fs::create_dir_all(root.join(name).join("device")).unwrap();
            std::fs::write(root.join(name).join("device/report_descriptor"), descriptor).unwrap();
        }
        std::fs::create_dir_all(root.join("hidraw9")).unwrap(); // no descriptor
        assert_eq!(scan_hidraw(&root), BTreeSet::from(["hidraw3".to_owned()]));
        assert!(scan_hidraw(&root.join("missing")).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn security_key_identity() {
        let dir = temp_dir("identity");
        let sk = dir.join("work_key");
        std::fs::write(sk.with_extension("pub"), "sk-ssh-ed25519@openssh.com AAAA me\n").unwrap();
        let plain = dir.join("id_ed25519_sk");
        std::fs::write(dir.join("id_ed25519_sk.pub"), "ssh-ed25519 AAAA me\n").unwrap();
        assert!(is_security_key_identity(sk.to_str().unwrap()));
        assert!(
            !is_security_key_identity(plain.to_str().unwrap()),
            ".pub wins over the name"
        );
        assert!(
            is_security_key_identity(dir.join("other_sk").to_str().unwrap()),
            "fallback: name"
        );
        assert!(!is_security_key_identity(dir.join("id_rsa").to_str().unwrap()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn windows_compatible_ids() {
        let yubikey = [
            "HID_DEVICE_SYSTEM_FIDO".to_owned(),
            "HID_DEVICE_UP:F1D0_U:0001".to_owned(),
        ];
        assert!(is_fido_compatible_id(&yubikey));
        assert!(is_fido_compatible_id(&["hid_device_up:f1d0_u:0001".to_owned()]));
        let keyboard = [
            "HID_DEVICE_SYSTEM_KEYBOARD".to_owned(),
            "HID_DEVICE_UP:0001_U:0006".to_owned(),
        ];
        assert!(!is_fido_compatible_id(&keyboard));
        assert!(!is_fido_compatible_id(&[]));
    }

    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    #[test]
    fn watcher_starts_and_stops() {
        let w = SecurityKeyWatcher::start(KeyCallbacks {
            on_plugged: None,
            on_removed: None,
        })
        .unwrap();
        let _ = w.is_present();
        let t = std::time::Instant::now();
        drop(w);
        assert!(t.elapsed() < Duration::from_secs(2));
    }
}
