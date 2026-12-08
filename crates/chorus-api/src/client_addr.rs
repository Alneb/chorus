//! The client's address behind reverse proxies (docs/design/AUTH.md §"Client address").
//!
//! Every place that needs "who is this, network-wise" (the pairing start limit, the address shown
//! on the approval page, the password-login limiter) takes [`ClientAddr`], never the raw
//! [`Peer`]. `X-Forwarded-For` is read **only** when the TCP peer is one of the configured
//! forwarding proxies ([`ForwardedFor`]); anyone else could write the header themselves.
//!
//! The chain is walked from the right: entries appended by trusted proxies are skipped, and the
//! first untrusted hop is the client. The left-most entry is whatever the client sent, so taking
//! it would let a client pick its own address (dodging a limit, or framing someone else). A
//! malformed entry stops the walk at the last hop we can vouch for. Ported from the owner's
//! fileparty (`fp-auth/src/client_ip.rs`, AGPL-3.0-or-later), the same algorithm as nginx's
//! `real_ip_recursive on`.
//!
//! Header trust (`Remote-User`, mode `proxy-header`) still keys on the TCP peer: the proxy that
//! vouches for a person is the one that connected, not an address it reports.

use std::net::IpAddr;
use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::request::Parts;

use crate::{ApiState, Peer};

/// At most this many hops are walked; a longer chain stops at the last trusted one.
const MAX_HOPS: usize = 32;

/// Proxies whose `X-Forwarded-For` is believed (`--forwarded-for-from`, plus `--trusted-proxy` in
/// mode `proxy-header`). Empty: the header is never read, the TCP peer is the client.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ForwardedFor {
    proxies: Vec<IpAddr>,
}

impl ForwardedFor {
    /// Trust nobody's header (nothing in front of chorus).
    pub fn none() -> Self {
        Self::default()
    }

    /// Trust these proxies' headers. Addresses are canonicalised (`::ffff:10.0.0.2` =
    /// `10.0.0.2`) and checked with [`check_proxy_addr`].
    pub fn new(proxies: impl IntoIterator<Item = IpAddr>) -> Result<Self, String> {
        let mut out: Vec<IpAddr> = Vec::new();
        for ip in proxies {
            let ip = ip.to_canonical();
            check_proxy_addr(ip)?;
            if !out.contains(&ip) {
                out.push(ip);
            }
        }
        Ok(Self { proxies: out })
    }

    pub fn proxies(&self) -> &[IpAddr] {
        &self.proxies
    }

    fn trusts(&self, ip: IpAddr) -> bool {
        self.proxies.contains(&ip)
    }

    /// The client's address for a request from `peer` (already canonical) with `headers`.
    pub fn client(&self, peer: Option<IpAddr>, headers: &HeaderMap) -> Option<IpAddr> {
        let peer = peer?;
        if !self.trusts(peer) {
            return Some(peer);
        }
        // Several `X-Forwarded-For` lines are one list, in order (RFC 9110 §5.3): walk them
        // last line first, each right to left.
        let mut last_trusted = peer;
        let hops = headers.get_all("x-forwarded-for").iter().rev().flat_map(|line| {
            // A non-text line is garbage like any malformed entry: it stops the walk.
            let entries: Vec<Option<&str>> = match line.to_str() {
                Ok(s) => s.rsplit(',').map(|h| Some(h.trim())).collect(),
                Err(_) => vec![None],
            };
            entries
        });
        for hop in hops.take(MAX_HOPS) {
            let Some(ip) = hop.and_then(parse_hop) else {
                // Written by, or before, a hop we trust: stop at what we can vouch for.
                return Some(last_trusted);
            };
            if !self.trusts(ip) {
                return Some(ip);
            }
            last_trusted = ip;
        }
        Some(last_trusted)
    }
}

/// Refuse proxy addresses that can't be a peer: `0.0.0.0`/`::` (a listen address, not a
/// proxy), multicast and broadcast. Shared by `--trusted-proxy` and `--forwarded-for-from`.
pub fn check_proxy_addr(ip: IpAddr) -> Result<(), String> {
    let bad = ip.is_unspecified() || ip.is_multicast() || matches!(ip, IpAddr::V4(v4) if v4.is_broadcast());
    if bad { Err(format!("{ip} can't be a proxy's address (unspecified, multicast or broadcast)")) } else { Ok(()) }
}

/// One hop: `1.2.3.4`, `1.2.3.4:5678`, `::1`, `[::1]:5678`; canonical.
fn parse_hop(s: &str) -> Option<IpAddr> {
    if let Ok(ip) = s.parse::<IpAddr>() {
        return Some(ip.to_canonical());
    }
    if let Some(rest) = s.strip_prefix('[') {
        return rest.split_once(']')?.0.parse::<IpAddr>().ok().map(|ip| ip.to_canonical());
    }
    // `host:port` is IPv4 only here: a bare IPv6 address has parsed above.
    let (host, port) = s.rsplit_once(':')?;
    port.parse::<u16>().ok()?;
    host.parse::<std::net::Ipv4Addr>().ok().map(IpAddr::V4)
}

/// The client's address: the TCP peer, or what a trusted forwarding proxy says (see the module
/// docs). `None` only when the server has no connect info (in-process tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientAddr(pub Option<IpAddr>);

impl FromRequestParts<Arc<ApiState>> for ClientAddr {
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<ApiState>,
    ) -> impl std::future::Future<Output = Result<Self, Self::Rejection>> + Send {
        let Peer(peer) = Peer::of(parts);
        std::future::ready(Ok(Self(state.forwarded_for.client(peer, &parts.headers))))
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn xff(lines: &[&'static str]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for l in lines {
            h.append("x-forwarded-for", HeaderValue::from_static(l));
        }
        h
    }

    fn client(trusted: &[&str], peer: &str, lines: &[&'static str]) -> String {
        let f = ForwardedFor::new(trusted.iter().map(|s| ip(s))).unwrap();
        f.client(Some(ip(peer)), &xff(lines)).unwrap().to_string()
    }

    #[test]
    fn a_trusted_proxy_names_the_client() {
        assert_eq!(client(&["10.0.0.1"], "10.0.0.1", &["9.9.9.9"]), "9.9.9.9");
        assert_eq!(client(&["10.0.0.1"], "10.0.0.1", &[]), "10.0.0.1", "no header: the proxy itself");
    }

    #[test]
    fn an_untrusted_peer_cant_forge_its_address() {
        assert_eq!(client(&["10.0.0.1"], "8.8.8.8", &["1.1.1.1"]), "8.8.8.8");
        assert_eq!(client(&[], "8.8.8.8", &["1.1.1.1"]), "8.8.8.8", "nothing configured");
    }

    #[test]
    fn forged_left_entries_are_skipped() {
        // The client sent `X-Forwarded-For: 1.1.1.1`; nginx appended the real 9.9.9.9.
        assert_eq!(client(&["10.0.0.1"], "10.0.0.1", &["1.1.1.1, 9.9.9.9"]), "9.9.9.9");
    }

    #[test]
    fn chains_of_trusted_proxies_and_several_lines() {
        let t = ["10.0.0.1", "10.0.0.2"];
        assert_eq!(client(&t, "10.0.0.1", &["9.9.9.9, 10.0.0.2"]), "9.9.9.9");
        assert_eq!(client(&t, "10.0.0.1", &["1.1.1.1, 9.9.9.9", "10.0.0.2"]), "9.9.9.9", "two lines, one list");
        assert_eq!(client(&t, "10.0.0.1", &["10.0.0.2"]), "10.0.0.2", "all trusted: the left-most");
    }

    #[test]
    fn garbage_stops_at_the_last_trusted_hop() {
        let t = ["10.0.0.1", "10.0.0.2"];
        assert_eq!(client(&t, "10.0.0.1", &["evil, 10.0.0.2"]), "10.0.0.2");
        assert_eq!(client(&t, "10.0.0.1", &["9.9.9.9, evil"]), "10.0.0.1");
        assert_eq!(client(&t, "10.0.0.1", &[""]), "10.0.0.1", "empty header");
        assert_eq!(client(&t, "10.0.0.1", &["9.9.9.9:abc"]), "10.0.0.1", "bad port");
        let mut h = HeaderMap::new();
        h.append("x-forwarded-for", HeaderValue::from_bytes(b"\xff\xfe").unwrap());
        let f = ForwardedFor::new([ip("10.0.0.1")]).unwrap();
        assert_eq!(f.client(Some(ip("10.0.0.1")), &h), Some(ip("10.0.0.1")), "not text");
    }

    #[test]
    fn ports_brackets_and_mapped_addresses() {
        let t = ["10.0.0.1"];
        assert_eq!(client(&t, "10.0.0.1", &["[2001:db8::1]:443"]), "2001:db8::1");
        assert_eq!(client(&t, "10.0.0.1", &["2001:db8::1"]), "2001:db8::1");
        assert_eq!(client(&t, "10.0.0.1", &["9.9.9.9:5678"]), "9.9.9.9");
        assert_eq!(client(&t, "10.0.0.1", &["::ffff:9.9.9.9"]), "9.9.9.9");
        // A dual-stack listener reports the proxy as ::ffff:10.0.0.1: trusted all the same.
        assert_eq!(client(&["::ffff:10.0.0.1"], "10.0.0.1", &["9.9.9.9"]), "9.9.9.9");
    }

    #[test]
    fn long_chains_stop_at_the_hop_limit() {
        let t = ["10.0.0.1"];
        let long: &'static str = Box::leak(vec!["10.0.0.1"; MAX_HOPS + 5].join(", ").into_boxed_str());
        assert_eq!(client(&t, "10.0.0.1", &[long]), "10.0.0.1");
    }

    #[test]
    fn no_connect_info_means_no_address() {
        assert_eq!(ForwardedFor::none().client(None, &xff(&["9.9.9.9"])), None);
    }

    #[test]
    fn nonsense_proxy_addresses_are_refused() {
        for bad in ["0.0.0.0", "::", "224.0.0.1", "255.255.255.255", "ff02::1"] {
            assert!(ForwardedFor::new([ip(bad)]).is_err(), "{bad}");
        }
        let f = ForwardedFor::new([ip("::ffff:10.0.0.1"), ip("10.0.0.1")]).unwrap();
        assert_eq!(f.proxies(), [ip("10.0.0.1")], "canonical and deduplicated");
    }
}
