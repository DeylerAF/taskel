//! Which addresses are public (milestone M6 security review; M5-0S, item 7). One filter serves every outbound call of the server:
//! the provider calls of the assistant (`assistant::providers`) and the client metadata fetch of the OAuth milestone (M5-A). A
//! range is refused in this one place. The filter says what an address is; each caller decides what a refusal means.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Whether `ip` is an address of the public internet.
///
/// Refused, IPv4: loopback, private, shared (`100.64.0.0/10`), link-local, multicast, broadcast, documentation, unspecified and
/// `0.0.0.0/8`, and the benchmarking range (`198.18.0.0/15`), the IETF protocol assignments (`192.0.0.0/24`) and the reserved class E
/// (`240.0.0.0/4`) (M7-0S, item 4). Refused, IPv6: loopback, unspecified, multicast, unique-local (`fc00::/7`), link-local (`fe80::/10`),
/// site-local (`fec0::/10`, deprecated), documentation (`2001:db8::/32` and `3fff::/20`), Teredo (`2001::/32`), and every prefix that
/// carries an IPv4 address inside it, whatever
/// that address is: NAT64 (`64:ff9b::/96` and `64:ff9b:1::/48`), 6to4 (`2002::/16`), IPv4-compatible (`::/96`) and
/// IPv4-translated (`::ffff:0:0:0/96`). An IPv4-mapped IPv6 address (`::ffff:a.b.c.d`) is judged as its IPv4 address.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => public_v4(v4),
            None => public_v6(v6),
        },
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [first, second, third, ..] = ip.octets();
    let shared = first == 100 && (second & 0xc0) == 0x40;
    let this_network = first == 0;
    // The benchmarking range (RFC 2544, `198.18.0.0/15`), the IETF protocol assignments (RFC 6890, `192.0.0.0/24`) and the reserved
    // class E (RFC 1112, `240.0.0.0/4`, which holds the limited broadcast too).
    let benchmarking = first == 198 && (second & 0xfe) == 18;
    let protocol_assignments = first == 192 && second == 0 && third == 0;
    let reserved = first >= 240;
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || shared
        || this_network
        || benchmarking
        || protocol_assignments
        || reserved)
}

fn public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let unique_local = s[0] & 0xfe00 == 0xfc00;
    let link_local = s[0] & 0xffc0 == 0xfe80;
    let documentation = s[0] == 0x2001 && s[1] == 0x0db8;
    // The documentation range of RFC 9637 (`3fff::/20`) and the site-local range that RFC 3879 deprecated (`fec0::/10`).
    let documentation_new = s[0] == 0x3fff && s[1] & 0xf000 == 0;
    let site_local = s[0] & 0xffc0 == 0xfec0;
    let teredo = s[0] == 0x2001 && s[1] == 0x0000;
    let six_to_four = s[0] == 0x2002;
    let nat64 = s[0] == 0x0064 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0];
    let nat64_local = s[0] == 0x0064 && s[1] == 0xff9b && s[2] == 0x0001;
    let ipv4_compatible = s[..6] == [0, 0, 0, 0, 0, 0];
    let ipv4_translated = s[..4] == [0, 0, 0, 0] && s[4] == 0xffff && s[5] == 0;
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || unique_local
        || link_local
        || site_local
        || documentation
        || documentation_new
        || teredo
        || six_to_four
        || nat64
        || nat64_local
        || ipv4_compatible
        || ipv4_translated)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(text: &str) -> IpAddr {
        text.parse().expect("an address")
    }

    #[test]
    fn the_public_addresses_are_public() {
        for public in [
            "93.184.216.34",
            "1.1.1.1",
            "100.63.255.255",
            "100.128.0.1",
            "2606:4700:4700::1111",
            "2a00:1450:4001::200e",
            "2001:4860:4860::8888",
            "::ffff:8.8.8.8",
        ] {
            assert!(is_public(address(public)), "{public}");
        }
    }

    #[test]
    fn the_ipv4_ranges_that_are_not_public_are_refused() {
        for internal in [
            "127.0.0.1",
            "10.0.0.5",
            "172.16.4.1",
            "192.168.10.5",
            "169.254.169.254",
            "100.100.1.1",
            "0.0.0.0",
            "0.1.2.3",
            "224.0.0.1",
            "255.255.255.255",
            "192.0.2.1",
            "198.18.0.1",
            "198.19.255.255",
            "192.0.0.8",
            "240.0.0.1",
            "250.1.2.3",
        ] {
            assert!(!is_public(address(internal)), "{internal}");
        }
    }

    #[test]
    fn the_ipv6_ranges_that_are_not_public_are_refused() {
        for internal in [
            "::1",
            "::",
            "fe80::1",
            "fc00::5",
            "ff02::1",
            "2001:db8::1",
            "2001:0:4136:e378:8000:63bf:3fff:fdd2",
            "2002:0a00:0001::1",
            "fec0::1",
            "feff::1",
            "3fff::1",
            "3fff:0fff:ffff::1",
        ] {
            assert!(!is_public(address(internal)), "{internal}");
        }
    }

    #[test]
    fn an_ipv4_mapped_address_is_judged_as_its_ipv4_address() {
        assert!(!is_public(address("::ffff:10.0.0.1")));
        assert!(!is_public(address("::ffff:127.0.0.1")));
        assert!(is_public(address("::ffff:8.8.8.8")));
    }

    #[test]
    fn a_prefix_that_carries_an_ipv4_address_is_refused_whatever_the_address() {
        // NAT64 (RFC 6052), the local-use NAT64 prefix (RFC 8215), 6to4 (RFC 3056), IPv4-compatible (RFC 4291 before its
        // deprecation) and IPv4-translated (RFC 2765) addresses: each embeds a private address, a loopback one and a public one.
        for embedded in [
            "64:ff9b::a00:1",
            "64:ff9b::7f00:1",
            "64:ff9b::808:808",
            "64:ff9b:1::a00:1",
            "64:ff9b:1:0:0:0:808:808",
            "2002:a00:1::",
            "2002:7f00:1::",
            "2002:808:808::",
            "::a00:1",
            "::7f00:1",
            "::808:808",
            "::ffff:0:a00:1",
            "::ffff:0:808:808",
        ] {
            assert!(!is_public(address(embedded)), "{embedded}");
        }
    }

    #[test]
    fn a_neighbour_of_a_refused_prefix_stays_public() {
        // The prefixes are exact: the address next to each one is an ordinary public address.
        assert!(is_public(address("2001:4860:4860::8888")));
        assert!(is_public(address("2620:fe::fe")));
        assert!(is_public(address("2003::1")));
        assert!(is_public(address("64:ff9c::1")));
        assert!(is_public(address("2001:1::1")));
        // The same holds for the ranges of M7-0S, item 4: the address next to each is public.
        assert!(is_public(address("198.20.0.1")));
        assert!(is_public(address("192.0.1.1")));
        assert!(is_public(address("3fff:1000::1")));
    }
}
