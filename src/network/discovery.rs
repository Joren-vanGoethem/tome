//! Finding share servers on the local network: a client broadcasts
//! [`QUERY`] to [`DISCOVERY_PORT`]; every server answers with its name and
//! HTTP port. The access key is never part of discovery.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::DISCOVERY_PORT;

/// The broadcast payload.
pub const QUERY: &[u8] = b"TOME-DISCOVER-1";
/// Largest answer read.
const MAX_REPLY: usize = 1024;

/// A server's answer to [`QUERY`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Announcement {
    pub name: String,
    pub port: u16,
}

/// A server that answered, ready to show in a list.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub name: String,
    /// `ip:port`, as typed in the address field.
    pub address: String,
}

/// Broadcasts a query and collects answers for `wait`.
pub fn search(wait: Duration) -> std::io::Result<Vec<Found>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.set_broadcast(true)?;
    socket.send_to(QUERY, (Ipv4Addr::BROADCAST, DISCOVERY_PORT))?;
    let deadline = Instant::now() + wait;
    let mut found: Vec<Found> = Vec::new();
    let mut buffer = [0u8; MAX_REPLY];
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        socket.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
        let Ok((size, from)) = socket.recv_from(&mut buffer) else {
            break;
        };
        let Some(entry) = parse_reply(&buffer[..size], from) else {
            continue;
        };
        if !found.contains(&entry) {
            found.push(entry);
        }
    }
    Ok(found)
}

fn parse_reply(bytes: &[u8], from: SocketAddr) -> Option<Found> {
    let announcement: Announcement = serde_json::from_slice(bytes).ok()?;
    Some(Found {
        name: announcement.name,
        address: format!("{}:{}", from.ip(), announcement.port),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_name_the_sender_address() {
        let reply = serde_json::to_vec(&Announcement {
            name: "desk".into(),
            port: 7878,
        })
        .unwrap();
        let from: SocketAddr = "192.168.1.5:7879".parse().unwrap();
        let found = parse_reply(&reply, from).unwrap();
        assert_eq!(found.address, "192.168.1.5:7878");
        assert_eq!(found.name, "desk");
        assert!(parse_reply(b"garbage", from).is_none());
    }
}
