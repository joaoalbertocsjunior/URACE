//! Shared network utility types used across P2P security modules.
//!
//! Centralises /24 subnet parsing that was previously duplicated in
//! `inbound_monitor`, `sybil_gate`, and `kademlia`.

use serde::{Deserialize, Serialize};

/// First 3 octets of an IPv4 address, representing a /24 subnet.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Subnet24(pub [u8; 3]);

/// Parse the /24 subnet from an endpoint string like `"1.2.3.4:9000"`.
///
/// Returns `None` if the endpoint does not contain a valid IPv4 address with
/// all four octets in range 0–255.
pub fn subnet24_from_endpoint(endpoint: &str) -> Option<Subnet24> {
    let host = if let Some(pos) = endpoint.rfind(':') {
        &endpoint[..pos]
    } else {
        endpoint
    };
    let host = host.trim_matches('[').trim_matches(']');
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() == 4 {
        let a = parts[0].parse::<u8>().ok()?;
        let b = parts[1].parse::<u8>().ok()?;
        let c = parts[2].parse::<u8>().ok()?;
        let _d = parts[3].parse::<u8>().ok()?;
        Some(Subnet24([a, b, c]))
    } else {
        None
    }
}

/// Extract a /24 subnet prefix string from an endpoint address.
///
/// Returns `"a.b.c"` for IPv4 endpoints like `"1.2.3.4:9000"`.
/// Returns `"g1:g2:g3"` (best-effort /48) for IPv6-style addresses.
/// Returns `None` for addresses that cannot be parsed into at least 3 groups.
pub fn subnet_prefix_str(addr: &str) -> Option<String> {
    if let Some(s) = subnet24_from_endpoint(addr) {
        return Some(format!("{}.{}.{}", s.0[0], s.0[1], s.0[2]));
    }
    // IPv6 fallback: strip brackets, strip port, take first 3 colon-separated groups.
    let addr = addr.trim_start_matches('[');
    let ip_part = if let Some(colon) = addr.rfind(':') {
        let after = &addr[colon + 1..];
        if after.chars().all(|c| c.is_ascii_digit()) {
            &addr[..colon]
        } else {
            addr
        }
    } else {
        addr
    };
    let ip_part = ip_part.trim_end_matches(']');
    let groups: Vec<&str> = ip_part.split(':').collect();
    if groups.len() >= 3 {
        Some(format!("{}:{}:{}", groups[0], groups[1], groups[2]))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipv4_with_port() {
        assert_eq!(subnet_prefix_str("1.2.3.4:9000"), Some("1.2.3".into()));
        assert_eq!(subnet_prefix_str("10.0.0.1:0"), Some("10.0.0".into()));
    }

    #[test]
    fn ipv4_without_port() {
        assert_eq!(subnet_prefix_str("192.168.1.5"), Some("192.168.1".into()));
    }

    #[test]
    fn subnet24_from_endpoint_valid() {
        assert_eq!(
            subnet24_from_endpoint("1.2.3.4:9000"),
            Some(Subnet24([1, 2, 3]))
        );
        assert_eq!(
            subnet24_from_endpoint("10.0.0.1:8080"),
            Some(Subnet24([10, 0, 0]))
        );
    }

    #[test]
    fn subnet24_from_endpoint_invalid() {
        assert_eq!(subnet24_from_endpoint("not-an-ip"), None);
        assert_eq!(subnet24_from_endpoint(""), None);
    }

    #[test]
    fn ipv6_bare() {
        assert_eq!(subnet_prefix_str("2001:db8::1"), Some("2001:db8:".into()));
    }
}
