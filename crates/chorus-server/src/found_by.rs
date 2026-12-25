//! Jellyfin's apps look for servers by asking the whole network over UDP; this answers them [G-462].
//! Off unless asked for (`--jellyfin-discovery`): it opens a port to the network.

use std::net::{IpAddr, SocketAddr};

use anyhow::Context;
use serde_json::json;
use tokio::net::UdpSocket;
use tracing::{info, warn};

/// Where Jellyfin's apps ask.
const PORT: u16 = 7359;
const QUESTION: &str = "who is jellyfinserver?";

/// Who may find the server by asking the network.
#[derive(Debug, clap::Args)]
pub struct FoundByArgs {
    /// Let Jellyfin apps on the same network find this server by themselves: answers on UDP port 7359 with
    /// --public-url.
    #[arg(long, env = "CHORUS_JELLYFIN_DISCOVERY", default_value_t = false, action = clap::ArgAction::Set)]
    pub jellyfin_discovery: bool,
}

impl FoundByArgs {
    /// Where Jellyfin apps that ask are sent, if they are answered at all.
    pub fn address(&self, public_url: &str) -> Option<String> {
        self.jellyfin_discovery.then(|| format!("{}/jellyfin", public_url.trim_end_matches('/')))
    }
}

/// Listen for apps that ask, and tell them `address`; without one nobody listens.
///
/// # Errors
/// The port is taken: another Jellyfin runs on this machine.
pub async fn start(address: Option<String>, server_id: String) -> anyhow::Result<()> {
    let Some(address) = address else { return Ok(()) };
    let socket = UdpSocket::bind(("0.0.0.0", PORT)).await;
    let socket = socket.with_context(|| format!("--jellyfin-discovery: opening UDP port {PORT}"))?;
    tokio::spawn(async move { answer(socket, &address, &server_id).await });
    Ok(())
}

/// Answer who asks on `socket` with `address`, for as long as the server runs.
async fn answer(socket: UdpSocket, address: &str, server_id: &str) {
    let reply = json!({ "Address": address, "Id": server_id, "Name": "chorus", "EndpointAddress": null }).to_string();
    info!(address, port = PORT, "Jellyfin apps on this network find the server");
    let mut asked = [0; 64];
    loop {
        match socket.recv_from(&mut asked).await {
            Ok((n, from)) if near(from) && is_question(&asked[..n]) => {
                if let Err(e) = socket.send_to(reply.as_bytes(), from).await {
                    warn!(error = %e, "a Jellyfin app asked and got no answer");
                }
            }
            Ok(_) => {}
            Err(e) => {
                warn!(error = %e, "listening for Jellyfin apps");
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
        }
    }
}

fn is_question(said: &[u8]) -> bool {
    std::str::from_utf8(said).is_ok_and(|s| s.trim().eq_ignore_ascii_case(QUESTION))
}

/// Only this network is answered: the sender of a UDP packet can be made up, and the answer is longer than the
/// question.
fn near(from: SocketAddr) -> bool {
    match from.ip().to_canonical() {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_loopback(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_app_that_asks_is_told_the_address() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let at = server.local_addr().unwrap();
        tokio::spawn(async move { answer(server, "http://10.0.0.2:4533/jellyfin", "abc").await });
        let app = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        app.send_to(b"something else", at).await.unwrap();
        app.send_to(b"Who is JellyfinServer?", at).await.unwrap();
        let mut got = [0; 512];
        let (n, _) = app.recv_from(&mut got).await.unwrap();
        let said: serde_json::Value = serde_json::from_slice(&got[..n]).unwrap();
        assert_eq!((&said["Address"], &said["Id"]), (&json!("http://10.0.0.2:4533/jellyfin"), &json!("abc")));
    }

    #[test]
    fn nobody_outside_is_answered() {
        for (from, answered) in [("192.168.1.4:1", true), ("[::ffff:10.0.0.3]:1", true), ("8.8.8.8:1", false)] {
            assert_eq!(near(from.parse().unwrap()), answered, "{from}");
        }
    }
}
