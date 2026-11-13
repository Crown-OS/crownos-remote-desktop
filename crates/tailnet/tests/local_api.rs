//! The client against a stand-in for tailscaled: a Unix socket answering fixed JSON.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use crownos_tailnet::{LocalApi, Route, TailnetError, UserId};

const STATUS: &str = r#"{"BackendState":"Running",
  "Self":{"ID":"nSELF","HostName":"desk","DNSName":"desk.example.ts.net.","OS":"linux","UserID":7,
          "Online":true,"TailscaleIPs":["100.64.0.1"],"Relay":"fra","CurAddr":""},
  "Peer":{"k":{"ID":"nPEER","HostName":"laptop","DNSName":"laptop.example.ts.net.","OS":"linux",
          "UserID":7,"Online":true,"TailscaleIPs":["100.64.0.2"],"Relay":"fra","CurAddr":"198.51.100.4:1"}},
  "User":{"7":{"ID":7,"LoginName":"ada@example.com","DisplayName":"Ada"}}}"#;
const WHOIS: &str = r#"{"Node":{"StableID":"nPEER","Name":"laptop.example.ts.net.","User":7},
  "UserProfile":{"ID":7,"LoginName":"ada@example.com","DisplayName":"Ada"}}"#;

static NEXT_SOCKET: AtomicU32 = AtomicU32::new(0);

/// Serves one request per connection until the listener is dropped with its directory.
fn fake_tailscaled() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "crownos-tailnet-{}-{}.sock",
        std::process::id(),
        NEXT_SOCKET.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).expect("a fresh socket path binds");
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut request = Vec::new();
            let mut chunk = [0u8; 256];
            while !request.ends_with(b"\r\n\r\n") {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&chunk[..read]),
                }
            }
            let request = String::from_utf8_lossy(&request);
            let (status, body) = if request.starts_with("GET /localapi/v0/status") {
                ("200 OK", STATUS)
            } else if request.starts_with("GET /localapi/v0/whois?addr=100.64.0.2") {
                ("200 OK", WHOIS)
            } else {
                ("404 Not Found", "no match for IP\n")
            };
            let _ = write!(
                stream,
                "HTTP/1.0 {status}\r\nContent-Type: application/json\r\n\r\n{body}"
            );
        }
    });
    path
}

#[test]
fn snapshot_lists_this_machine_and_its_peers() {
    let api = LocalApi::at(fake_tailscaled());
    let snapshot = api
        .snapshot()
        .unwrap_or_else(|error| panic!("snapshot: {error}"));
    assert_eq!(snapshot.this.name, "desk");
    assert_eq!(snapshot.peers.len(), 1);
    let laptop = snapshot
        .peer_called("laptop")
        .map(|peer| (peer.route, peer.user));
    assert_eq!(laptop, Some((Route::Direct, UserId(7))));
}

#[test]
fn whois_names_the_node_and_its_account() {
    let api = LocalApi::at(fake_tailscaled());
    let address = "100.64.0.2".parse().expect("an address");
    let identity = api
        .whois(address)
        .unwrap_or_else(|error| panic!("whois: {error}"));
    assert_eq!(identity.node.0, "nPEER");
    assert_eq!(identity.node_name, "laptop.example.ts.net");
    assert_eq!(identity.user, UserId(7));
}

#[test]
fn an_address_outside_the_tailnet_is_refused() {
    let api = LocalApi::at(fake_tailscaled());
    let address = "192.0.2.1".parse().expect("an address");
    assert!(matches!(
        api.whois(address),
        Err(TailnetError::NotATailnetAddress(refused)) if refused == address
    ));
}

#[test]
fn a_missing_daemon_is_a_socket_error() {
    let api = LocalApi::at("/nonexistent/tailscaled.sock");
    assert!(matches!(api.snapshot(), Err(TailnetError::Socket { .. })));
}
