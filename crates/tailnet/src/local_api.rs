use std::io::{Read, Write};
use std::net::IpAddr;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

use crate::error::TailnetError;
use crate::peer::{PeerIdentity, Snapshot};
use crate::status::{Status, WhoIs};

pub const DEFAULT_SOCKET: &str = "/var/run/tailscale/tailscaled.sock";
/// The host name tailscaled expects on local API requests; the socket path is the real address.
const HOST: &str = "local-tailscaled.sock";
/// A status document with every peer stays far below this.
const MAX_RESPONSE: u64 = 8 << 20;
const HEADER_END: &[u8] = b"\r\n\r\n";
const HTTP_OK: u16 = 200;
const HTTP_NOT_FOUND: u16 = 404;

/// A client of tailscaled's local API, one request per connection.
#[derive(Debug, Clone)]
pub struct LocalApi {
    socket: PathBuf,
}

impl Default for LocalApi {
    fn default() -> Self {
        Self::at(DEFAULT_SOCKET)
    }
}

impl LocalApi {
    pub fn at(socket: impl Into<PathBuf>) -> Self {
        Self {
            socket: socket.into(),
        }
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Every node on the tailnet and this machine's own addresses.
    ///
    /// # Errors
    ///
    /// Fails when tailscaled is unreachable or not running.
    pub fn snapshot(&self) -> Result<Snapshot, TailnetError> {
        let status: Status = self.get("/localapi/v0/status?peers=true")?;
        Snapshot::try_from(status)
    }

    /// Who owns `address`, as the coordination server vouches for it.
    ///
    /// # Errors
    ///
    /// Fails with [`TailnetError::NotATailnetAddress`] for an address no node holds, and when
    /// tailscaled is unreachable.
    pub fn whois(&self, address: IpAddr) -> Result<PeerIdentity, TailnetError> {
        let path = format!("/localapi/v0/whois?addr={address}");
        match self.get::<WhoIs>(&path) {
            Ok(whois) => Ok(PeerIdentity::from(whois)),
            Err(TailnetError::Status {
                status: HTTP_NOT_FOUND,
                ..
            }) => Err(TailnetError::NotATailnetAddress(address)),
            Err(error) => Err(error),
        }
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, TailnetError> {
        let socket = |source| TailnetError::Socket {
            path: self.socket.clone(),
            source,
        };
        let mut stream = UnixStream::connect(&self.socket).map_err(socket)?;
        // HTTP/1.0 keeps the reply unchunked and closed by the server, so the body is simply
        // everything after the headers.
        let request =
            format!("GET {path} HTTP/1.0\r\nHost: {HOST}\r\nSec-Tailscale: localapi\r\n\r\n");
        stream.write_all(request.as_bytes()).map_err(socket)?;
        let mut response = Vec::new();
        stream
            .take(MAX_RESPONSE)
            .read_to_end(&mut response)
            .map_err(socket)?;
        let (status, body) = split_response(&response)?;
        if status != HTTP_OK {
            return Err(TailnetError::Status {
                path: path.to_owned(),
                status,
            });
        }
        Ok(serde_json::from_slice(body)?)
    }
}

/// The status code and the body of a raw HTTP response.
fn split_response(response: &[u8]) -> Result<(u16, &[u8]), TailnetError> {
    let header_end = response
        .windows(HEADER_END.len())
        .position(|window| window == HEADER_END)
        .ok_or(TailnetError::MalformedResponse)?;
    let (head, rest) = response.split_at(header_end);
    let body = rest.get(HEADER_END.len()..).unwrap_or_default();
    let status = std::str::from_utf8(head)
        .ok()
        .and_then(|head| head.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or(TailnetError::MalformedResponse)?;
    Ok((status, body))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[test]
    fn splits_status_and_body() {
        let response = b"HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{\"a\":1}";
        let (status, body) = split_response(response).expect("a complete response");
        assert_eq!(status, 200);
        assert_eq!(body, b"{\"a\":1}");
    }

    #[test]
    fn a_reply_without_headers_is_malformed() {
        assert!(matches!(
            split_response(b"garbage"),
            Err(TailnetError::MalformedResponse)
        ));
        assert!(matches!(
            split_response(b"HTTP/1.0 \r\n\r\n"),
            Err(TailnetError::MalformedResponse)
        ));
    }
}
