//! IP masking for AI answers (ADR 0062, module option `mask-ips`): IPv4 keeps three octets (`192.0.2.x`), IPv6 the
//! first three groups (`2001:db8:1::x`). Applied to every string of an answer – rows, group keys, samples – after the
//! evaluation, so counting still sees the full address. The Data tab shows full values.

use std::net::{Ipv4Addr, Ipv6Addr};

use serde_json::Value;

fn ipv4(token: &str) -> Option<String> {
    let ip: Ipv4Addr = token.parse().ok()?;
    let [a, b, c, _] = ip.octets();
    Some(format!("{a}.{b}.{c}.x"))
}

fn ipv6(token: &str) -> Option<String> {
    if token.matches(':').count() < 2 {
        return None;
    }
    let ip: Ipv6Addr = token.parse().ok()?;
    if let Some(v4) = ip.to_ipv4_mapped() {
        return ipv4(&v4.to_string()).map(|m| format!("::ffff:{m}"));
    }
    let s = ip.segments();
    Some(format!("{:x}:{:x}:{:x}::x", s[0], s[1], s[2]))
}

/// Every IPv4 / IPv6 address in `text` masked.
pub fn mask_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut token = String::new();
    let flush = |token: &mut String, out: &mut String| {
        if !token.is_empty() {
            let masked = ipv4(token).or_else(|| ipv6(token));
            out.push_str(masked.as_deref().unwrap_or(token));
            token.clear();
        }
    };
    for ch in text.chars() {
        if ch.is_ascii_hexdigit() || ch == '.' || ch == ':' {
            token.push(ch);
        } else {
            flush(&mut token, &mut out);
            out.push(ch);
        }
    }
    flush(&mut token, &mut out);
    out
}

/// Masks the strings of a JSON value in place (keys stay).
pub fn mask_value(value: &mut Value) {
    match value {
        Value::String(s) => {
            let masked = mask_text(s);
            if masked != *s {
                *s = masked;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(mask_value),
        Value::Object(o) => o.values_mut().for_each(mask_value),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks() {
        assert_eq!(mask_text("from 192.0.2.77 port 22"), "from 192.0.2.x port 22");
        assert_eq!(mask_text("[2001:db8:1:2::5]:443"), "[2001:db8:1::x]:443");
        assert_eq!(mask_text("1.2.3 v10.0 12:30:45 cafe"), "1.2.3 v10.0 12:30:45 cafe");
        assert_eq!(mask_text("::ffff:192.0.2.1"), "::ffff:192.0.2.x");
        assert_eq!(mask_text("192.0.2.1,198.51.100.2"), "192.0.2.x,198.51.100.x");
    }
}
