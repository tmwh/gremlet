//! Which network addresses the platform and the worker refuse to reach on someone's behalf: a
//! push endpoint a member registers, a page a team fetches. One table for both, so the server
//! and the worker refuse the same addresses for the same reasons.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Why an address may not be reached, if it may not: loopback, private, link-local, shared,
/// multicast, or reserved, with an IPv4 address inside an IPv6 one judged as that IPv4 address.
pub fn forbidden(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(ip) => forbidden_v4(ip),
        IpAddr::V6(ip) => forbidden_v6(ip),
    }
}

fn forbidden_v4(ip: Ipv4Addr) -> Option<&'static str> {
    let [a, b, c, _] = ip.octets();
    Some(match (a, b, c) {
        (127, ..) => "a loopback address",
        (10, ..) | (172, 16..=31, _) | (192, 168, _) => "a private address",
        (169, 254, _) => "a link-local address",
        (100, 64..=127, _) => "a shared (carrier-grade NAT) address",
        (224..=239, ..) => "a multicast address",
        (0 | 240..=255, ..)
        | (192, 0, 0 | 2)
        | (198, 18 | 19, _)
        | (198, 51, 100)
        | (203, 0, 113) => "a reserved address",
        _ => return None,
    })
}

fn forbidden_v6(ip: Ipv6Addr) -> Option<&'static str> {
    if let Some(v4) = embedded_v4(ip) {
        return forbidden_v4(v4);
    }
    let s = ip.segments();
    Some(match s {
        _ if ip.is_loopback() => "a loopback address",
        [0xfc00..=0xfdff, ..] => "a private address",
        [0xfe80..=0xfebf, ..] => "a link-local address",
        [0xfec0..=0xfeff, ..] => "a site-local address",
        [0xff00..=0xffff, ..] => "a multicast address",
        [0x64, 0xff9b, 1, ..] => "a private address",
        [0x100, 0, 0, 0, ..] | [0x2001, 0 | 0x0db8, ..] | [0, ..] => "a reserved address",
        _ => return None,
    })
}

/// The IPv4 address inside an IPv4-mapped, IPv4-compatible, NAT64, or 6to4 address.
fn embedded_v4(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    let v4 = |high: u16, low: u16| {
        let [a, b] = high.to_be_bytes();
        let [c, d] = low.to_be_bytes();
        Ipv4Addr::new(a, b, c, d)
    };
    match ip.segments() {
        [0, 0, 0, 0, 0, 0xffff, high, low] => Some(v4(high, low)),
        [0, 0, 0, 0, 0, 0, high, low] if !ip.is_loopback() && !ip.is_unspecified() => {
            Some(v4(high, low))
        }
        [0x64, 0xff9b, 0, 0, 0, 0, high, low] => Some(v4(high, low)),
        [0x2002, high, low, ..] => Some(v4(high, low)),
        _ => None,
    }
}

/// A host name as names are compared: lowercase, without the trailing dot that names the same
/// host. An internationalized name is compared in the ASCII form a URL parser gives it.
pub fn host_key(host: &str) -> String {
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// Whether `ip` is inside `network`/`prefix`, both of one family.
pub fn in_network(ip: IpAddr, network: IpAddr, prefix: u8) -> bool {
    match (ip, network) {
        (IpAddr::V4(ip), IpAddr::V4(network)) => {
            let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
            u32::from(ip) & mask == u32::from(network) & mask
        }
        (IpAddr::V6(ip), IpAddr::V6(network)) => {
            let mask = u128::MAX.checked_shl(128 - u32::from(prefix)).unwrap_or(0);
            u128::from(ip) & mask == u128::from(network) & mask
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_classified_with_embedded_ipv4_decoded() {
        let table = [
            ("8.8.8.8", None),
            ("2606:4700:4700::1111", None),
            ("2a00:1450:4001:80b::200a", None),
            ("127.0.0.1", Some("a loopback address")),
            ("::1", Some("a loopback address")),
            ("0.0.0.0", Some("a reserved address")),
            ("::", Some("a reserved address")),
            ("10.1.2.3", Some("a private address")),
            ("172.20.1.1", Some("a private address")),
            ("192.168.0.1", Some("a private address")),
            ("169.254.169.254", Some("a link-local address")),
            ("100.100.1.1", Some("a shared (carrier-grade NAT) address")),
            ("224.0.0.1", Some("a multicast address")),
            ("255.255.255.255", Some("a reserved address")),
            ("198.18.0.1", Some("a reserved address")),
            ("fd12::1", Some("a private address")),
            ("fe80::1", Some("a link-local address")),
            ("fec0::1", Some("a site-local address")),
            ("feff::1", Some("a site-local address")),
            ("ff02::1", Some("a multicast address")),
            ("::ffff:127.0.0.1", Some("a loopback address")),
            ("::ffff:8.8.8.8", None),
            ("::10.0.0.1", Some("a private address")),
            ("64:ff9b::a00:1", Some("a private address")),
            ("64:ff9b::808:808", None),
            ("64:ff9b:1::1", Some("a private address")),
            ("2002:a9fe:a9fe::1", Some("a link-local address")),
            ("100::1", Some("a reserved address")),
            ("2001::1", Some("a reserved address")),
            ("2001:db8::1", Some("a reserved address")),
        ];
        for (ip, kind) in table {
            assert_eq!(forbidden(ip.parse().unwrap()), kind, "{ip}");
        }
    }

    #[test]
    fn host_names_compare_without_case_or_the_trailing_dot() {
        assert_eq!(host_key("Push.Example.NET."), "push.example.net");
        assert_eq!(host_key("localhost."), host_key("LOCALHOST"));
        assert_eq!(host_key("xn--bcher-kva.example"), "xn--bcher-kva.example");
    }

    #[test]
    fn networks_contain_their_addresses() {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        assert!(in_network(ip("10.1.2.3"), ip("10.0.0.0"), 8));
        assert!(!in_network(ip("11.1.2.3"), ip("10.0.0.0"), 8));
        assert!(in_network(ip("fd00::5"), ip("fd00::"), 64));
        assert!(!in_network(ip("10.1.2.3"), ip("fd00::"), 8));
        assert!(in_network(ip("8.8.8.8"), ip("0.0.0.0"), 0));
    }
}
