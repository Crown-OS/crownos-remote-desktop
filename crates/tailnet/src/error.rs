use std::net::IpAddr;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum TailnetError {
    #[error("tailscaled is not reachable at {path}: {source}")]
    Socket {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("tailscaled answered {status} to {path}")]
    Status { path: String, status: u16 },
    #[error("tailscaled sent a malformed HTTP response")]
    MalformedResponse,
    #[error("tailscaled sent unexpected JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("tailscaled is {0}, not running")]
    NotRunning(String),
    #[error("{0} is not an address on this tailnet")]
    NotATailnetAddress(IpAddr),
}
