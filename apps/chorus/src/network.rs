//! Which network the desktop is on. The phone's system tells its app of another one; here the way out is looked at
//! now and then: what the server and YouTube are asked through is another one when the own address there is.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};
use std::time::Duration;

use chorus_client_core::session::Session;

const EVERY: Duration = Duration::from_secs(5);

/// The own address on the way out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    V4(Ipv4Addr),
    /// Only its network's half: the other changes by itself every day.
    V6([u16; 4]),
}

fn way(own: IpAddr) -> Way {
    match own {
        IpAddr::V4(own) => Way::V4(own),
        IpAddr::V6(own) => {
            let [a, b, c, d, ..] = own.segments();
            Way::V6([a, b, c, d])
        }
    }
}

/// The address that would be used to reach `there`. Nothing is sent: connecting a UDP socket only picks the way.
fn own(any: IpAddr, there: IpAddr) -> Option<IpAddr> {
    let socket = UdpSocket::bind((any, 0)).ok()?;
    socket.connect((there, 9)).ok()?;
    socket.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_unspecified())
}

/// The way out now; `None` without a network. The addresses asked about are kept for examples, so nobody has them.
fn look() -> Option<Way> {
    let v4 = || own(Ipv4Addr::UNSPECIFIED.into(), Ipv4Addr::new(192, 0, 2, 1).into());
    let v6 = || own(Ipv6Addr::UNSPECIFIED.into(), Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1).into());
    v4().or_else(v6).map(way)
}

/// What to tell the session: `true` on another network, `false` on none.
fn news(before: Option<Way>, now: Option<Way>) -> Option<bool> {
    (before != now).then_some(now.is_some())
}

/// Tell `session` of every change, for as long as it runs.
pub async fn watch(session: Session) {
    let mut before = look();
    loop {
        tokio::time::sleep(EVERY).await;
        let now = look();
        if let Some(on) = news(before, now) {
            tracing::info!(on, "another network");
            session.network(on);
        }
        before = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_address_is_another_network() {
        let (home, away) = (way([192, 168, 1, 5].into()), way([10, 0, 0, 7].into()));
        assert_eq!(news(Some(home), Some(home)), None);
        assert_eq!(news(Some(home), Some(away)), Some(true));
        assert_eq!(news(Some(home), None), Some(false));
        assert_eq!(news(None, None), None);
        assert_eq!(news(None, Some(home)), Some(true));
    }

    #[test]
    fn the_changing_half_of_an_ipv6_address_is_no_news() {
        let one = way(Ipv6Addr::new(0x2a00, 1, 2, 3, 4, 5, 6, 7).into());
        let next_day = way(Ipv6Addr::new(0x2a00, 1, 2, 3, 9, 9, 9, 9).into());
        let elsewhere = way(Ipv6Addr::new(0x2a00, 1, 2, 4, 4, 5, 6, 7).into());
        assert_eq!(news(Some(one), Some(next_day)), None);
        assert_eq!(news(Some(one), Some(elsewhere)), Some(true));
    }
}
