//! Network change detection: LAN ↔ WLAN in the office means a different network and
//! a new IP – existing ssh connections are dead, even if ssh only notices after its keepalive timeout (`ServerAlive`
//! 15 × 3). The engine then ends jump/terminal masters, tears down mounts and reconnects tunnels.
//!
//! **Signature** = interfaces with a routable address + default gateways (per interface). An earlier version used
//! `NWPathMonitor` (`availableInterfaces` + `gateways`), which missed the silent loss of the LAN adapter `en7` while
//! the VPN carried the jump host (seen 2026-11-12, backlog): only `en0` was listed. Here every interface with an IPv4
//! address (name + address) or a non-link-local IPv6 address (name only – temporary IPv6 addresses rotate and must not
//! look like a network change) counts, plus every default route (also the interface-scoped ones on macOS). Virtual
//! bridges of containers/VMs (`docker0`, `br-*`, `veth*`, `bridge100`, …) are ignored: starting a container must not
//! reconnect tunnels (each reconnect needs a security key touch).
//!
//! **Events**: a routing socket wakes the watcher thread (macOS `PF_ROUTE`, Linux rtnetlink with
//! `RTMGRP_LINK | IPV4/IPV6_IFADDR | IPV4/IPV6_ROUTE`); the signature is recomputed at most every 500 ms after events
//! and every 2 s anyway (fallback when the socket cannot be opened). Both are plain sockets – no `SystemConfiguration` /
//! Network framework FFI, no entitlements. Gateways: macOS `sysctl(NET_RT_FLAGS, RTF_GATEWAY)` route dump, Linux
//! `/proc/net/route` + `/proc/net/ipv6_route`.
//!
//! **Debounce** (3 s): switching produces several updates (offline, new interface, gateway); offline (no
//! default gateway) cancels a pending change and waits for the new network; the first signature is only remembered.

use std::collections::BTreeSet;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Delay before a change is reported (3 s).
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_secs(3);
const POLL_INTERVAL: Duration = Duration::from_secs(2);
const MIN_RECHECK: Duration = Duration::from_millis(500);
const STOP_CHECK: Duration = Duration::from_millis(500);

/// Callback type of the watchers in this crate.
pub type Callback = Box<dyn Fn() + Send + Sync>;

#[derive(Debug)]
pub enum NetError {
    Io(std::io::Error),
    Unsupported,
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "network watcher failed: {e}"),
            Self::Unsupported => f.write_str("network watching is not supported on this OS yet"),
        }
    }
}

impl std::error::Error for NetError {}

/// An address of an interface (from `getifaddrs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceAddress {
    pub interface: String,
    pub address: IpAddr,
}

/// A default route.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Gateway {
    pub interface: String,
    pub address: IpAddr,
}

/// What identifies "the network we are on". Compared as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkSignature(String);

impl fmt::Display for NetworkSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Interfaces of container/VM bridges and Apple's peer-to-peer links – they come and go without a network change.
pub fn is_ignored_interface(name: &str) -> bool {
    const PREFIXES: [&str; 18] = [
        "lo", "docker", "br-", "veth", "virbr", "vboxnet", "vmnet", "lxcbr", "lxdbr", "cni", "flannel", "podman",
        "bridge", "awdl", "llw", "anpi", "gif", "stf",
    ];
    PREFIXES.iter().any(|p| name.starts_with(p))
}

fn is_link_local_v6(a: &Ipv6Addr) -> bool {
    (a.segments()[0] & 0xffc0) == 0xfe80
}

/// Builds the signature; `None` = offline (no usable default gateway). Gateways only count on interfaces with a
/// routable address: macOS keeps link-local IPv6 default routes (`fe80::%utun0`) on the system `utun` interfaces of
/// iCloud/Private Relay, which carry no traffic of ours (seen while testing on macOS 26).
pub fn signature_from(addresses: &[InterfaceAddress], gateways: &[Gateway]) -> Option<NetworkSignature> {
    let routable: BTreeSet<(String, String)> = addresses
        .iter()
        .filter(|a| !is_ignored_interface(&a.interface))
        .filter_map(|a| match a.address {
            IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_link_local() => Some((a.interface.clone(), v4.to_string())),
            IpAddr::V6(v6) if !v6.is_loopback() && !is_link_local_v6(&v6) => {
                Some((a.interface.clone(), "v6".to_owned()))
            }
            _ => None,
        })
        .collect();
    let gateways: BTreeSet<String> = gateways
        .iter()
        .filter(|g| routable.iter().any(|(name, _)| *name == g.interface))
        .map(|g| format!("{}>{}", g.interface, g.address))
        .collect();
    if gateways.is_empty() {
        return None;
    }
    let interfaces: Vec<String> = routable
        .into_iter()
        .map(|(name, address)| format!("{name}={address}"))
        .collect();
    Some(NetworkSignature(format!(
        "{}|{}",
        interfaces.join(","),
        gateways.into_iter().collect::<Vec<_>>().join(",")
    )))
}

/// The current signature (`Ok(None)` = offline).
pub fn current_signature() -> Result<Option<NetworkSignature>, NetError> {
    let (addresses, gateways) = imp::snapshot()?;
    Ok(signature_from(&addresses, &gateways))
}

/// Debounce state machine (pure, see module docs): every *different* update restarts
/// the delay, returning to the last reported signature cancels it, offline cancels it.
#[derive(Debug, Clone)]
pub struct Debouncer {
    delay: Duration,
    last: Option<NetworkSignature>,
    pending: Option<(NetworkSignature, Instant)>,
}

impl Debouncer {
    pub fn new(delay: Duration) -> Self {
        Self {
            delay,
            last: None,
            pending: None,
        }
    }

    /// Feeds an observation (the watcher also re-observes unchanged signatures – those keep the deadline).
    pub fn observe(&mut self, signature: Option<NetworkSignature>, now: Instant) {
        let Some(signature) = signature else {
            self.pending = None; // offline – wait for the new network
            return;
        };
        let Some(last) = &self.last else {
            self.last = Some(signature);
            return;
        };
        if *last == signature {
            self.pending = None;
        } else if self.pending.as_ref().is_none_or(|(p, _)| *p != signature) {
            self.pending = Some((signature, now + self.delay));
        }
    }

    /// When the pending change is due.
    pub fn deadline(&self) -> Option<Instant> {
        self.pending.as_ref().map(|(_, d)| *d)
    }

    /// True once when the pending change is due (it becomes the new reference signature).
    pub fn fire(&mut self, now: Instant) -> bool {
        match self.pending.take() {
            Some((signature, deadline)) if deadline <= now => {
                self.last = Some(signature);
                true
            }
            other => {
                self.pending = other;
                false
            }
        }
    }
}

/// Watches the network on its own thread and calls `on_change` (on that thread) after a debounced change.
/// Dropping the watcher stops the thread (within ≈0.5 s).
pub struct NetworkWatcher {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for NetworkWatcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetworkWatcher").finish_non_exhaustive()
    }
}

impl NetworkWatcher {
    pub fn start(on_change: Callback) -> Result<Self, NetError> {
        Self::start_with(DEFAULT_DEBOUNCE, on_change)
    }

    pub fn start_with(debounce: Duration, on_change: Callback) -> Result<Self, NetError> {
        current_signature()?; // fail early on an unsupported OS / unreadable state
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("molecp-network-watcher".into())
            .spawn(move || run(&flag, debounce, &on_change))
            .map_err(NetError::Io)?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for NetworkWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(unix)]
type EventFd = std::os::fd::OwnedFd;
#[cfg(not(unix))]
type EventFd = std::convert::Infallible;

/// Waits up to `wait` for a routing event and drains the socket (the messages are only a trigger; an overrun
/// `ENOBUFS` also means "something changed"). Without a socket it just sleeps.
#[cfg(unix)]
fn wait_for_event(events: Option<&EventFd>, wait: Duration, buffer: &mut [u8]) -> bool {
    let Some(fd) = events else {
        std::thread::sleep(wait);
        return false;
    };
    if !sys::poll_readable(fd, wait).unwrap_or(false) {
        return false;
    }
    for _ in 0..1024 {
        if !matches!(sys::recv_nonblocking(fd, buffer), Ok(Some(_))) {
            break;
        }
    }
    true
}

#[cfg(not(unix))]
fn wait_for_event(_events: Option<&EventFd>, wait: Duration, _buffer: &mut [u8]) -> bool {
    std::thread::sleep(wait);
    false
}

fn run(stop: &AtomicBool, debounce: Duration, on_change: &Callback) {
    let events: Option<EventFd> = imp::event_socket().ok(); // None → polling only
    let mut debouncer = Debouncer::new(debounce);
    debouncer.observe(current_signature().ok().flatten(), Instant::now());
    let mut last_check = Instant::now();
    let mut dirty = false;
    let mut buffer = vec![0u8; 16 * 1024];
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        let mut wait = STOP_CHECK;
        if let Some(deadline) = debouncer.deadline() {
            wait = wait.min(deadline.saturating_duration_since(now));
        }
        if wait_for_event(events.as_ref(), wait, &mut buffer) {
            dirty = true;
        }
        let now = Instant::now();
        let since = now.duration_since(last_check);
        if (dirty && since >= MIN_RECHECK) || since >= POLL_INTERVAL {
            dirty = false;
            last_check = now;
            if let Ok(signature) = current_signature() {
                debouncer.observe(signature, now);
            }
        }
        if debouncer.fire(Instant::now()) {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(on_change));
        }
    }
}

/// Parses `/proc/net/route` (IPv4): default routes = destination 0, mask 0, flags UP|GATEWAY. Addresses are the
/// kernel's in-memory `__be32` printed as a host integer, so the native byte order gives the address bytes.
pub fn parse_proc_net_route(text: &str) -> Vec<Gateway> {
    const RTF_UP: u32 = 0x1;
    const RTF_GATEWAY: u32 = 0x2;
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let destination = u32::from_str_radix(f.get(1)?, 16).ok()?;
            let gateway = u32::from_str_radix(f.get(2)?, 16).ok()?;
            let flags = u32::from_str_radix(f.get(3)?, 16).ok()?;
            let mask = u32::from_str_radix(f.get(7)?, 16).ok()?;
            let is_default = destination == 0 && mask == 0 && flags & (RTF_UP | RTF_GATEWAY) == RTF_UP | RTF_GATEWAY;
            let interface = (*f.first()?).to_owned();
            is_default.then_some(Gateway {
                interface,
                address: IpAddr::V4(Ipv4Addr::from(gateway.to_ne_bytes())),
            })
        })
        .collect()
}

/// Parses `/proc/net/ipv6_route`: `dest plen src splen nexthop metric refcnt use flags iface`; default = `::/0`
/// with the GATEWAY flag and a next hop.
pub fn parse_proc_net_ipv6_route(text: &str) -> Vec<Gateway> {
    const RTF_GATEWAY: u32 = 0x2;
    fn v6(hex: &str) -> Option<Ipv6Addr> {
        if hex.len() != 32 {
            return None;
        }
        let mut bytes = [0u8; 16];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
        }
        Some(Ipv6Addr::from(bytes))
    }
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let destination = v6(f.first()?)?;
            let prefix = u8::from_str_radix(f.get(1)?, 16).ok()?;
            let next_hop = v6(f.get(4)?)?;
            let flags = u32::from_str_radix(f.get(8)?, 16).ok()?;
            let is_default =
                destination.is_unspecified() && prefix == 0 && flags & RTF_GATEWAY != 0 && !next_hop.is_unspecified();
            let interface = (*f.get(9)?).to_owned();
            is_default.then_some(Gateway {
                interface,
                address: IpAddr::V6(next_hop),
            })
        })
        .collect()
}

/// Parses a macOS routing table dump (`sysctl NET_RT_FLAGS`): `rt_msghdr` (`header_len` bytes) followed by the
/// sockaddrs named in `rtm_addrs`, each padded to 4 bytes. Returns (interface index, gateway) of default routes
/// (destination 0.0.0.0 / :: with an all-zero netmask). KAME embeds the scope id into link-local IPv6 addresses
/// (`fe80:4::1`) – it is cleared so the gateway text stays stable.
pub fn parse_route_dump(data: &[u8], header_len: usize, af_inet6: u8) -> Vec<(u16, IpAddr)> {
    const RTF_GATEWAY: i32 = 0x2;
    // sockaddr slots in RTA_* bit order: 0 = destination, 1 = gateway, 2 = netmask
    const RTAX_MAX: usize = 8;
    const AF_INET: u8 = 2;

    fn read_u16(d: &[u8], at: usize) -> Option<u16> {
        Some(u16::from_ne_bytes(d.get(at..at + 2)?.try_into().ok()?))
    }
    fn read_i32(d: &[u8], at: usize) -> Option<i32> {
        Some(i32::from_ne_bytes(d.get(at..at + 4)?.try_into().ok()?))
    }
    /// Address bytes of a sockaddr (missing bytes of a truncated netmask count as zero).
    fn address(sa: &[u8], af_inet6: u8) -> Option<IpAddr> {
        let len = usize::from(*sa.first()?);
        let family = *sa.get(1)?;
        let byte = |i: usize| if i < len { sa.get(i).copied().unwrap_or(0) } else { 0 };
        if family == AF_INET || (len <= 8 && family != af_inet6) {
            return Some(IpAddr::V4(Ipv4Addr::new(byte(4), byte(5), byte(6), byte(7))));
        }
        if family == af_inet6 {
            let mut b = [0u8; 16];
            for (i, x) in b.iter_mut().enumerate() {
                *x = byte(8 + i);
            }
            return Some(IpAddr::V6(Ipv6Addr::from(b)));
        }
        None
    }

    let mut result = Vec::new();
    let mut offset = 0;
    while let Some(msglen) = read_u16(data, offset).map(usize::from) {
        if msglen == 0 {
            break;
        }
        let message = data.get(offset..(offset + msglen).min(data.len())).unwrap_or(&[]);
        offset += msglen;
        let (Some(index), Some(flags), Some(addrs)) =
            (read_u16(message, 4), read_i32(message, 8), read_i32(message, 12))
        else {
            continue;
        };
        if flags & RTF_GATEWAY == 0 {
            continue;
        }
        let mut sockaddrs: [Option<&[u8]>; RTAX_MAX] = [None; RTAX_MAX];
        let mut at = header_len;
        for (bit, slot) in sockaddrs.iter_mut().enumerate() {
            if addrs & (1 << bit) == 0 {
                continue;
            }
            let Some(&len) = message.get(at) else { break };
            let len = usize::from(len);
            *slot = Some(message.get(at..(at + len.max(2)).min(message.len())).unwrap_or(&[]));
            at += if len == 0 { 4 } else { (len + 3) & !3 };
        }
        let (Some(dst), Some(gw)) = (sockaddrs[0], sockaddrs[1]) else {
            continue;
        };
        let Some(destination) = address(dst, af_inet6) else {
            continue;
        };
        let Some(&gateway_family) = gw.get(1) else { continue };
        if gateway_family != AF_INET && gateway_family != af_inet6 {
            continue; // AF_LINK gateway = interface route
        }
        let netmask_zero = match sockaddrs[2] {
            Some(mask) if mask.first() == Some(&0) => true,
            Some(mask) => address(mask, af_inet6).is_some_and(|m| m.is_unspecified()),
            None => false, // host route
        };
        if !destination.is_unspecified() || !netmask_zero {
            continue;
        }
        let Some(mut gateway) = address(gw, af_inet6) else {
            continue;
        };
        if let IpAddr::V6(v6) = gateway
            && is_link_local_v6(&v6)
        {
            let mut seg = v6.segments();
            seg[1] = 0;
            gateway = IpAddr::V6(Ipv6Addr::from(seg));
        }
        result.push((index, gateway));
    }
    result
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{Gateway, InterfaceAddress, NetError, parse_route_dump, sys};
    use std::os::fd::OwnedFd;

    pub fn snapshot() -> Result<(Vec<InterfaceAddress>, Vec<Gateway>), NetError> {
        let addresses = sys::interface_addresses().map_err(NetError::Io)?;
        let dump = sys::route_dump().map_err(NetError::Io)?;
        let af_inet6 = u8::try_from(libc::AF_INET6).unwrap_or(30);
        let gateways = parse_route_dump(&dump, std::mem::size_of::<libc::rt_msghdr>(), af_inet6)
            .into_iter()
            .filter_map(|(index, address)| {
                Some(Gateway {
                    interface: sys::interface_name(u32::from(index))?,
                    address,
                })
            })
            .collect();
        Ok((addresses, gateways))
    }

    pub fn event_socket() -> std::io::Result<OwnedFd> {
        sys::route_socket()
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{Gateway, InterfaceAddress, NetError, parse_proc_net_ipv6_route, parse_proc_net_route, sys};
    use std::os::fd::OwnedFd;

    pub fn snapshot() -> Result<(Vec<InterfaceAddress>, Vec<Gateway>), NetError> {
        let addresses = sys::interface_addresses().map_err(NetError::Io)?;
        let mut gateways = parse_proc_net_route(&std::fs::read_to_string("/proc/net/route").map_err(NetError::Io)?);
        // IPv6 may be disabled – then the file is missing
        if let Ok(text) = std::fs::read_to_string("/proc/net/ipv6_route") {
            gateways.extend(parse_proc_net_ipv6_route(&text));
        }
        Ok((addresses, gateways))
    }

    pub fn event_socket() -> std::io::Result<OwnedFd> {
        let groups = libc::RTMGRP_LINK
            | libc::RTMGRP_IPV4_IFADDR
            | libc::RTMGRP_IPV6_IFADDR
            | libc::RTMGRP_IPV4_ROUTE
            | libc::RTMGRP_IPV6_ROUTE;
        sys::netlink_socket(libc::NETLINK_ROUTE, u32::try_from(groups).unwrap_or(0))
    }
}

/// Windows (ADR 0064): the adapter list of `GetAdaptersAddresses`, polled every 2 s (no event socket); virtual
/// switches (Hyper-V / WSL, `VirtualBox`, `VMware`) and loopback are left out like the Unix bridges.
#[cfg(windows)]
mod imp {
    use super::{Gateway, InterfaceAddress, NetError};

    pub fn snapshot() -> Result<(Vec<InterfaceAddress>, Vec<Gateway>), NetError> {
        let adapters = crate::ffi::windows::network_adapters().map_err(NetError::Io)?;
        let mut addresses = Vec::new();
        let mut gateways = Vec::new();
        for adapter in adapters.into_iter().filter(|a| !a.virtual_switch) {
            addresses.extend(adapter.addresses.iter().map(|address| InterfaceAddress {
                interface: adapter.name.clone(),
                address: *address,
            }));
            gateways.extend(
                adapter
                    .gateways
                    .iter()
                    .filter(|g| !g.is_unspecified())
                    .map(|address| Gateway {
                        interface: adapter.name.clone(),
                        address: *address,
                    }),
            );
        }
        Ok((addresses, gateways))
    }

    pub fn event_socket() -> std::io::Result<std::convert::Infallible> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod imp {
    use super::{Gateway, InterfaceAddress, NetError};

    pub fn snapshot() -> Result<(Vec<InterfaceAddress>, Vec<Gateway>), NetError> {
        Err(NetError::Unsupported)
    }

    pub fn event_socket() -> std::io::Result<std::convert::Infallible> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }
}

/// Socket and interface syscalls shared by the watchers of this crate (`fido.rs` uses the netlink helpers).
#[cfg(unix)]
pub(crate) mod sys {
    #![allow(unsafe_code)]
    use super::InterfaceAddress;
    use std::ffi::{CStr, c_int};
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::time::Duration;

    fn check(ret: c_int) -> std::io::Result<c_int> {
        if ret < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(ret)
        }
    }

    /// Waits until `fd` is readable or `timeout` passed.
    pub fn poll_readable(fd: &OwnedFd, timeout: Duration) -> std::io::Result<bool> {
        let mut pfd = libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ms = c_int::try_from(timeout.as_millis()).unwrap_or(c_int::MAX);
        // SAFETY: one valid pollfd, count 1.
        let n = unsafe { libc::poll(&raw mut pfd, 1, ms) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            return if e.kind() == std::io::ErrorKind::Interrupted {
                Ok(false)
            } else {
                Err(e)
            };
        }
        Ok(n > 0)
    }

    /// One message without blocking; `Ok(None)` when nothing is queued.
    pub fn recv_nonblocking(fd: &OwnedFd, buffer: &mut [u8]) -> std::io::Result<Option<usize>> {
        // SAFETY: the buffer is valid for its length.
        let n = unsafe {
            libc::recv(
                fd.as_raw_fd(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                libc::MSG_DONTWAIT,
            )
        };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            return if e.kind() == std::io::ErrorKind::WouldBlock {
                Ok(None)
            } else {
                Err(e)
            };
        }
        Ok(Some(usize::try_from(n).unwrap_or(0)))
    }

    /// All interface addresses (`getifaddrs`), only interfaces that are up.
    pub fn interface_addresses() -> std::io::Result<Vec<InterfaceAddress>> {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: getifaddrs allocates the list; freed below with freeifaddrs.
        check(unsafe { libc::getifaddrs(&raw mut list) })?;
        let mut result = Vec::new();
        let mut current = list;
        while !current.is_null() {
            // SAFETY: `current` is a node of the list returned by getifaddrs, valid until freeifaddrs.
            let entry = unsafe { &*current };
            current = entry.ifa_next;
            let up = entry.ifa_flags & u32::try_from(libc::IFF_UP).unwrap_or(0) != 0;
            if !up || entry.ifa_addr.is_null() || entry.ifa_name.is_null() {
                continue;
            }
            // SAFETY: ifa_name is a NUL terminated string owned by the list.
            let name = unsafe { CStr::from_ptr(entry.ifa_name) }.to_string_lossy().into_owned();
            // SAFETY: ifa_addr is non-null and points to a sockaddr whose family says which struct it is.
            let address = unsafe {
                match c_int::from((*entry.ifa_addr).sa_family) {
                    libc::AF_INET => {
                        let sin = std::ptr::read_unaligned(entry.ifa_addr.cast::<libc::sockaddr_in>());
                        Some(IpAddr::V4(Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr))))
                    }
                    libc::AF_INET6 => {
                        let sin6 = std::ptr::read_unaligned(entry.ifa_addr.cast::<libc::sockaddr_in6>());
                        Some(IpAddr::V6(Ipv6Addr::from(sin6.sin6_addr.s6_addr)))
                    }
                    _ => None,
                }
            };
            if let Some(address) = address {
                result.push(InterfaceAddress {
                    interface: name,
                    address,
                });
            }
        }
        // SAFETY: frees the list allocated above exactly once.
        unsafe { libc::freeifaddrs(list) };
        Ok(result)
    }

    /// Interface name of an index (`if_indextoname`).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn interface_name(index: u32) -> Option<String> {
        let mut buffer = [0 as libc::c_char; libc::IF_NAMESIZE + 1];
        // SAFETY: the buffer has at least IF_NAMESIZE bytes as required.
        let ptr = unsafe { libc::if_indextoname(index, buffer.as_mut_ptr()) };
        if ptr.is_null() {
            return None;
        }
        // SAFETY: on success the buffer holds a NUL terminated name.
        Some(
            unsafe { CStr::from_ptr(buffer.as_ptr()) }
                .to_string_lossy()
                .into_owned(),
        )
    }

    fn owned(fd: c_int) -> std::io::Result<OwnedFd> {
        let fd = check(fd)?;
        // SAFETY: `fd` was just returned by socket() and is owned by nobody else.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    /// macOS routing socket: every interface/address/route change produces a message.
    #[cfg(target_os = "macos")]
    pub fn route_socket() -> std::io::Result<OwnedFd> {
        // SAFETY: plain socket() call.
        let fd = owned(unsafe { libc::socket(libc::PF_ROUTE, libc::SOCK_RAW, libc::AF_UNSPEC) })?;
        // SAFETY: valid fd; FD_CLOEXEC so ssh children don't inherit it.
        unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        Ok(fd)
    }

    /// Routing table dump with gateway routes (`sysctl CTL_NET PF_ROUTE 0 AF_UNSPEC NET_RT_FLAGS RTF_GATEWAY`).
    #[cfg(target_os = "macos")]
    pub fn route_dump() -> std::io::Result<Vec<u8>> {
        let mut mib = [
            libc::CTL_NET,
            libc::PF_ROUTE,
            0,
            libc::AF_UNSPEC,
            libc::NET_RT_FLAGS,
            libc::RTF_GATEWAY,
        ];
        let count = libc::c_uint::try_from(mib.len()).unwrap_or(6);
        for _ in 0..5 {
            let mut size: libc::size_t = 0;
            // SAFETY: size query with a null buffer.
            check(unsafe {
                libc::sysctl(
                    mib.as_mut_ptr(),
                    count,
                    std::ptr::null_mut(),
                    &raw mut size,
                    std::ptr::null_mut(),
                    0,
                )
            })?;
            size += size / 4 + 512; // routes may be added in between
            let mut buffer = vec![0u8; size];
            // SAFETY: buffer valid for `size` bytes; sysctl sets `size` to the bytes written.
            let r = unsafe {
                libc::sysctl(
                    mib.as_mut_ptr(),
                    count,
                    buffer.as_mut_ptr().cast(),
                    &raw mut size,
                    std::ptr::null_mut(),
                    0,
                )
            };
            if r == 0 {
                buffer.truncate(size);
                return Ok(buffer);
            }
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::ENOMEM) {
                return Err(e);
            }
        }
        Err(std::io::Error::from_raw_os_error(libc::ENOMEM))
    }

    /// Linux netlink socket bound to multicast `groups` (rtnetlink events, kernel uevents).
    #[cfg(target_os = "linux")]
    pub fn netlink_socket(protocol: c_int, groups: u32) -> std::io::Result<OwnedFd> {
        // SAFETY: plain socket() call.
        let fd = owned(unsafe { libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, protocol) })?;
        // SAFETY: sockaddr_nl is plain data; zeroed then filled.
        let mut address: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
        address.nl_family = libc::sa_family_t::try_from(libc::AF_NETLINK).unwrap_or(16);
        address.nl_groups = groups;
        let len = libc::socklen_t::try_from(std::mem::size_of::<libc::sockaddr_nl>()).unwrap_or(12);
        // SAFETY: valid fd and a sockaddr_nl of the given length.
        check(unsafe { libc::bind(fd.as_raw_fd(), (&raw const address).cast(), len) })?;
        Ok(fd)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[allow(clippy::unnecessary_wraps)] // mirrors `observe`'s argument
    fn sig(s: &str) -> Option<NetworkSignature> {
        Some(NetworkSignature(s.to_owned()))
    }

    #[test]
    fn debounce_rules() {
        let t0 = Instant::now();
        let s = |secs: u64| t0 + Duration::from_secs(secs);
        let mut d = Debouncer::new(Duration::from_secs(3));
        d.observe(sig("lan"), s(0));
        assert!(!d.fire(s(10)), "first signature is only remembered");
        d.observe(None, s(11)); // offline
        d.observe(sig("wlan"), s(12));
        d.observe(sig("wlan"), s(14)); // re-observed: keeps the deadline
        assert!(!d.fire(s(14)));
        assert!(d.fire(s(15)));
        assert!(!d.fire(s(16)), "fires once");
        // flapping back to the reported network cancels
        d.observe(sig("lan"), s(20));
        d.observe(sig("wlan"), s(21));
        assert!(!d.fire(s(30)));
        // a further different update restarts the delay
        d.observe(sig("a"), s(40));
        d.observe(sig("b"), s(42));
        assert!(!d.fire(s(43)));
        assert!(d.fire(s(45)));
        // offline cancels a pending change
        d.observe(sig("c"), s(50));
        d.observe(None, s(51));
        assert!(!d.fire(s(60)));
    }

    fn addr(i: &str, a: &str) -> InterfaceAddress {
        InterfaceAddress {
            interface: i.into(),
            address: a.parse().unwrap(),
        }
    }

    fn gw(i: &str, a: &str) -> Gateway {
        Gateway {
            interface: i.into(),
            address: a.parse().unwrap(),
        }
    }

    #[test]
    fn signature_contents() {
        let addresses = vec![
            addr("en0", "192.168.1.5"),
            addr("en0", "fe80::1"),
            addr("en0", "2001:db8::1234"),
            addr("en7", "10.0.0.3"),
            addr("lo0", "127.0.0.1"),
            addr("utun4", "10.8.0.2"),
            addr("utun0", "fe80::abcd"),
            addr("bridge100", "192.168.64.1"),
            addr("docker0", "172.17.0.1"),
        ];
        let gateways = vec![
            gw("en0", "192.168.1.1"),
            gw("en7", "10.0.0.1"),
            gw("en0", "fe80::1"),
            gw("utun0", "fe80::"),
        ];
        let s = signature_from(&addresses, &gateways).unwrap().to_string();
        assert_eq!(
            s,
            "en0=192.168.1.5,en0=v6,en7=10.0.0.3,utun4=10.8.0.2|en0>192.168.1.1,en0>fe80::1,en7>10.0.0.1"
        );
        // en7 lost silently (backlog 2026-11-12) → different signature
        let without_en7 = signature_from(&addresses[..3], &gateways[..1]).unwrap();
        assert_ne!(without_en7.to_string(), s);
        // a rotated temporary IPv6 address does not change it
        let mut rotated = addresses.clone();
        rotated[2] = addr("en0", "2001:db8::9999");
        assert_eq!(signature_from(&rotated, &gateways).unwrap().to_string(), s);
        // no gateway = offline
        assert!(signature_from(&addresses, &[]).is_none());
        assert!(signature_from(&addresses, &[gw("docker0", "172.17.0.254")]).is_none());
    }

    #[test]
    fn proc_net_route_parsing() {
        let text = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
                    eth0\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
                    eth0\t0001A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n\
                    wlan0\t00000000\t0100000A\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
                    tun0\t00000000\t00000000\t0001\t0\t0\t0\t00000080\t0\t0\t0\n";
        let list = parse_proc_net_route(text);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].interface, "eth0");
        if cfg!(target_endian = "little") {
            assert_eq!(list[0].address, "192.168.1.1".parse::<IpAddr>().unwrap());
            assert_eq!(list[1].address, "10.0.0.1".parse::<IpAddr>().unwrap());
        }
    }

    #[test]
    fn proc_net_ipv6_route_parsing() {
        let text = "00000000000000000000000000000000 00 00000000000000000000000000000000 00 \
                    fe800000000000000000000000000001 00000400 00000001 00000000 00450003 eth0\n\
                    20010db8000000000000000000000000 40 00000000000000000000000000000000 00 \
                    00000000000000000000000000000000 00000100 00000001 00000000 00000001 eth0\n\
                    00000000000000000000000000000000 00 00000000000000000000000000000000 00 \
                    00000000000000000000000000000000 ffffffff 00000001 00000000 00200200 lo\n";
        let list = parse_proc_net_ipv6_route(text);
        assert_eq!(list, vec![gw("eth0", "fe80::1")]);
    }

    /// Builds a fake `rt_msghdr` + sockaddrs as the macOS kernel does.
    fn route_message(header_len: usize, index: u16, flags: i32, sockaddrs: &[(i32, Vec<u8>)]) -> Vec<u8> {
        let mut m = vec![0u8; header_len];
        m[4..6].copy_from_slice(&index.to_ne_bytes());
        m[8..12].copy_from_slice(&flags.to_ne_bytes());
        let addrs = sockaddrs.iter().fold(0, |a, (bit, _)| a | bit);
        m[12..16].copy_from_slice(&addrs.to_ne_bytes());
        for (_, sa) in sockaddrs {
            m.extend_from_slice(sa);
            let pad = if sa.is_empty() { 4 } else { (4 - sa.len() % 4) % 4 };
            m.extend(std::iter::repeat_n(0, pad));
        }
        let len = u16::try_from(m.len()).unwrap();
        m[0..2].copy_from_slice(&len.to_ne_bytes());
        m
    }

    fn sin(a: [u8; 4]) -> Vec<u8> {
        let mut v = vec![16, 2, 0, 0];
        v.extend_from_slice(&a);
        v.extend_from_slice(&[0; 8]);
        v
    }

    fn sin6(a: Ipv6Addr) -> Vec<u8> {
        let mut v = vec![28, 30, 0, 0, 0, 0, 0, 0];
        v.extend_from_slice(&a.octets());
        v.extend_from_slice(&[0; 4]);
        v
    }

    #[test]
    fn route_dump_parsing() {
        let h = 92;
        let mut dump = route_message(
            h,
            4,
            0x3,
            &[(1, sin([0; 4])), (2, sin([192, 168, 1, 1])), (4, vec![0, 0, 0, 0])],
        );
        // scoped default via en7 with a truncated netmask sockaddr (len 5, family 0)
        dump.extend(route_message(
            h,
            9,
            0x0100_0003,
            &[(1, sin([0; 4])), (2, sin([10, 0, 0, 1])), (4, vec![5, 0, 0, 0, 0])],
        ));
        // a non-default gateway route 10.8.0.0/16
        dump.extend(route_message(
            h,
            12,
            0x3,
            &[
                (1, sin([10, 8, 0, 0])),
                (2, sin([10, 8, 0, 1])),
                (4, vec![8, 0, 0, 0, 255, 255, 0, 0]),
            ],
        ));
        // a host route without netmask
        dump.extend(route_message(h, 4, 0x3, &[(1, sin([0; 4])), (2, sin([1, 2, 3, 4]))]));
        // IPv6 default via fe80:4::1 (KAME embedded scope)
        dump.extend(route_message(
            h,
            4,
            0x3,
            &[
                (1, sin6(Ipv6Addr::UNSPECIFIED)),
                (2, sin6("fe80:4::1".parse().unwrap())),
                (4, sin6(Ipv6Addr::UNSPECIFIED)),
            ],
        ));
        let list = parse_route_dump(&dump, h, 30);
        assert_eq!(
            list,
            vec![
                (4, "192.168.1.1".parse().unwrap()),
                (9, "10.0.0.1".parse().unwrap()),
                (4, "fe80::1".parse().unwrap())
            ]
        );
        assert!(parse_route_dump(&[0, 0], h, 30).is_empty());
        assert!(parse_route_dump(&[200, 0, 1], h, 30).is_empty());
    }

    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    #[test]
    fn snapshot_works() {
        // read-only; may be offline (None) in a container
        current_signature().unwrap();
    }

    /// The CI runner has a network: at least one adapter that is up with an address (the loopback is up too).
    #[cfg(windows)]
    #[test]
    fn windows_adapters_are_read() {
        let adapters = crate::ffi::windows::network_adapters().unwrap();
        assert!(adapters.iter().any(|a| !a.addresses.is_empty()), "{adapters:?}");
        assert!(adapters.iter().all(|a| !a.name.is_empty()), "{adapters:?}");
    }

    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    #[test]
    fn watcher_starts_and_stops() {
        let w = NetworkWatcher::start(Box::new(|| {})).unwrap();
        let t = Instant::now();
        drop(w);
        assert!(t.elapsed() < Duration::from_secs(2));
    }
}
